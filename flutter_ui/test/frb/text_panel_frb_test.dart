
import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/paragraph_panel_frb.dart';
import 'package:lumit_flutter/panels/properties_panel_frb.dart';
import 'package:lumit_flutter/panels/text_panel_frb.dart';
import 'package:lumit_flutter/panels/transform_rows_frb.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/widgets/colour_picker.dart';
import 'package:lumit_flutter/widgets/controls.dart' show Caret, HouseCheckbox, MenuRow;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  ({LumitState state, LumitUiState uiState, CompositionReference comp})
      withComp() {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    return (state: p.state, uiState: p.uiState, comp: comp);
  }

  Future<void> mount(WidgetTester tester, dynamic p, Widget panel) async {
    (p.uiState as LumitUiState).model.refresh();
    await tester.pumpWidget(hostPanel(
      child: panel,
      state: p.state as LumitState,
      uiState: p.uiState as LumitUiState,
      size: const Size(320, 700),
    ));
    await tester.pump();
  }

  Future<void> typeInto(WidgetTester tester, String name, String value) async {
    await tester.tap(find.byKey(ValueKey<String>(name)));
    await tester.pump();
    await tester.enterText(
        find.byWidgetPredicate(
            (w) => w is EditableText && w.focusNode.hasFocus),
        value);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
  }

  double anchorX(LayerReference layer) =>
      (layer.getTransform().anchorX as BridgeScalar_Static).field0;

  test('the plain style held in Dart is the engine\'s own', () {
    // A list is compared by identity in the generated classes, so the axes,
    // empty on both sides, are held together on their own.
    final engine = defaultTextStyle();
    expect(plainTextStyle.axes, isEmpty);
    expect(engine.axes, isEmpty);
    expect(plainTextStyle.features, isEmpty);
    expect(engine.features, isEmpty);
    expect(
        plainTextStyle.copyWith(axes: engine.axes, features: engine.features),
        engine);
    expect(plainParagraphStyle, defaultParagraphStyle());
  });

  group('Text panel (frb)', () {
    testWidgets('a selected text layer is restyled, one undo step a change',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.selectedLayer.value = text;
      await mount(tester, p, const TextPanelFrb());

      expect(find.text('Text'), findsOneWidget,
          reason: 'the heading names the layer being edited');

      await typeInto(tester, 'text-size', '96');
      expect(text.getText()!.size, 96);

      await typeInto(tester, 'text-tracking', '50');
      expect(text.getText()!.style.tracking, 50);

      await tester.tap(find.byKey(const ValueKey('text-kerning')));
      await tester.pump();
      await tester.tap(find.text('Metrics').last);
      await tester.pump();
      expect(text.getText()!.style.kerning, BridgeKerning.metrics);

      await tester.tap(find.byKey(const ValueKey('text-stroke-on')));
      await tester.pump();
      expect(text.getText()!.style.strokeOn, isTrue);

      p.state.project!.undo();
      expect(text.getText()!.style.strokeOn, isFalse);
      expect(text.getText()!.style.kerning, BridgeKerning.metrics,
          reason: 'one undo took back one change');
      p.uiState.model.refresh();

      await tester.tapAt(tester.getCenter(find.text('Text').first),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Reset'));
      await tester.pumpAndSettle();
      final reset = text.getText()!;
      expect((reset.size, reset.fill.g, reset.style.kerning),
          (plainTextSize, 1.0, BridgeKerning.metrics));
    });

    testWidgets('More shows the rest, and the capitals are one choice',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.selectedLayer.value = text;
      await mount(tester, p, const TextPanelFrb());

      expect(find.byKey(const ValueKey('text-all-caps')), findsNothing);
      await tester.tap(find.byKey(const ValueKey('text-more')));
      await tester.pump();

      await tester.tap(find.byKey(const ValueKey('text-all-caps')));
      await tester.pump();
      expect(text.getText()!.style.caps, BridgeCaps.all);
      await tester.tap(find.byKey(const ValueKey('text-small-caps')));
      await tester.pump();
      expect(text.getText()!.style.caps, BridgeCaps.small);
      await tester.tap(find.byKey(const ValueKey('text-small-caps')));
      await tester.pump();
      expect(text.getText()!.style.caps, BridgeCaps.normal);

      await typeInto(tester, 'text-scale-x', '50');
      expect(text.getText()!.style.scaleX, 50);

      expect(text.getText()!.style.leading, isNull);
      await tester.tap(find.byKey(const ValueKey('text-leading-auto')));
      await tester.pump();
      expect(text.getText()!.style.leading, closeTo(72 * 1.2, 1e-9));
    });

    testWidgets('every selected text layer takes the change, as one step',
        (tester) async {
      final p = withComp();
      final first = p.comp.addTextLayer();
      final second = p.comp.addTextLayer();
      p.uiState.setSelection([first, second]);
      await mount(tester, p, const TextPanelFrb());

      await typeInto(tester, 'text-tracking', '120');
      expect(first.getText()!.style.tracking, 120);
      expect(second.getText()!.style.tracking, 120);

      p.state.project!.undo();
      expect(first.getText()!.style.tracking, 0);
      expect(second.getText()!.style.tracking, 0);
    });

    testWidgets('a size picked from the list goes to every title in one step',
        (tester) async {
      final p = withComp();
      final first = p.comp.addTextLayer();
      final second = p.comp.addTextLayer();
      final was = [first, second].map((l) => l.getText()!.size).toList();
      p.uiState.setSelection([first, second]);
      await mount(tester, p, const TextPanelFrb());

      await tester.tap(find.descendant(
          of: find.byKey(const ValueKey('text-size')),
          matching: find.byType(Caret)));
      await tester.pumpAndSettle();
      await tester.tap(find.descendant(
          of: find.byType(MenuRow), matching: find.text('150 px')));
      await tester.pumpAndSettle();
      expect([first, second].map((l) => l.getText()!.size), [150, 150]);

      p.state.project!.undo();
      expect([first, second].map((l) => l.getText()!.size), was);
    });

    testWidgets('mixed text layers take one style and keep their own numbers',
        (tester) async {
      final p = withComp();
      final first = p.comp.addTextLayer();
      final second = p.comp.addTextLayer();
      void set(LayerReference layer, double size, double alpha, bool bold) {
        final d = layer.getText()!;
        layer.setText(
            document: d.copyWith(
                size: size,
                fill: BridgeColourRgba(r: 1, g: 1, b: 1, a: alpha),
                style: d.style.copyWith(fauxBold: bold)));
      }

      set(first, 72, 1, false);
      set(second, 100, 0.5, true);
      p.uiState.setSelection([first, second]);
      await mount(tester, p, const TextPanelFrb());
      await tester.tap(find.byKey(const ValueKey('text-more')));
      await tester.pump();

      await tester.tap(find.byKey(const ValueKey('text-faux-bold')));
      await tester.pump();
      expect(first.getText()!.style.fauxBold, second.getText()!.style.fauxBold);

      await tester.tap(find.byKey(const ValueKey('text-leading-auto')));
      await tester.pump();
      expect(first.getText()!.style.leading, closeTo(72 * 1.2, 1e-4));
      expect(second.getText()!.style.leading, closeTo(100 * 1.2, 1e-4));

      tester
          .widget<ColourSwatchButton>(find.byKey(const ValueKey('text-fill')))
          .onPicked(const PickedColour(1, 0, 0));
      await tester.pump();
      expect(second.getText()!.fill,
          const BridgeColourRgba(r: 1, g: 0, b: 0, a: 0.5));
      expect(first.getText()!.fill.a, 1);
    });

    testWidgets('Properties has one colour for a text layer and for a solid',
        (tester) async {
      await tester.binding.setSurfaceSize(const Size(400, 1000));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.setSelection([text]);
      await mount(tester, p, const PropertiesPanelFrb());
      BridgeTransform transform() => text.getTransform();
      final fill = find.byKey(const ValueKey('text-fill'));
      final keys = find.byKey(const ValueKey('kf-stopwatch-tf-ownColourR'));
      final tick =
          find.descendant(of: find.byType(TransformRowFrb), matching: find.byType(HouseCheckbox));

      expect(find.text('Fill'), findsOneWidget);
      expect(find.text('Colour'), findsNothing);
      expect(find.byKey(const ValueKey('tf-ownColourR')), findsNothing);
      await tester.ensureVisible(keys);
      await tester.tap(keys);
      await tester.pump();
      expect(transform().ownColour!.r, isA<BridgeScalar_Keyframed>());
      tester.widget<ColourSwatchButton>(fill).onPicked(const PickedColour(1, 0, 0));
      await tester.pump();
      expect([
        for (final k in (transform().ownColour!.g as BridgeScalar_Keyframed).field0) k.value
      ], [0]);

      await tester.tap(tick);
      await tester.pump();
      expect(text.getText()!.style.fillOn, isFalse);
      expect(keys, findsNothing);
      expect(fill, findsOneWidget);

      p.comp.addSolidLayer();
      p.uiState.model.refresh();
      final solid = p.uiState.model.layers
          .firstWhere((e) => e.info.solidSource != null)
          .layer;
      p.uiState.setSelection([solid]);
      await tester.pump();
      expect(find.byKey(const ValueKey('tf-ownColourR')), findsOneWidget);
      expect(find.byKey(const ValueKey('src-solid-width')), findsOneWidget);
      expect(find.byKey(const ValueKey('src-solid-colour')), findsNothing);
    });

    testWidgets('with no text layer selected it sets what new text is made in',
        (tester) async {
      final p = withComp();
      await mount(tester, p, const TextPanelFrb());

      await typeInto(tester, 'text-size', '48');
      await typeInto(tester, 'text-tracking', '25');
      expect(p.uiState.tools.textSize, 48);
      expect(p.uiState.tools.textStyle.tracking, 25);
    });

    testWidgets('a font this machine lacks is named, not hidden',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      final document = text.getText()!;
      text.setText(
        document: document.copyWith(
          style: document.style.copyWith(family: 'No Such Family 6f1c'),
        ),
      );
      p.uiState.selectedLayer.value = text;
      await mount(tester, p, const TextPanelFrb());
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 300)));
      await tester.pump();
      expect(find.text('No Such Family 6f1c (not installed)'), findsOneWidget);
    });

    testWidgets('a variable font shows its axes, and they reach the layer',
        (tester) async {
      // Bahnschrift is the variable font every Windows has. Without it there
      // is nothing to show.
      final axes = await tester
          .runAsync(() => textFontAxes(family: 'Bahnschrift', face: ''));
      if (axes == null || axes.every((a) => a.tag != 'wght')) return;
      final p = withComp();
      final text = p.comp.addTextLayer();
      final document = text.getText()!;
      text.setText(
        document: document.copyWith(
          style: document.style.copyWith(family: 'Bahnschrift'),
        ),
      );
      p.uiState.selectedLayer.value = text;
      await mount(tester, p, const TextPanelFrb());
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 300)));
      await tester.pump();
      expect(find.byKey(const ValueKey('text-axis-wght')), findsOneWidget);
      expect(find.byKey(const ValueKey('text-axis-spacing')), findsOneWidget);

      await typeInto(tester, 'text-axis-wght', '650');
      final style = text.getText()!.style;
      expect(style.axes.single.tag, 'wght');
      expect(style.axes.single.value, 650);

      await tester.tap(find.byKey(const ValueKey('text-axes-reset')));
      await tester.pump();
      expect(text.getText()!.style.axes, isEmpty);
    });

    testWidgets('a font that does not vary shows no axes', (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.selectedLayer.value = text;
      await mount(tester, p, const TextPanelFrb());
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 300)));
      await tester.pump();
      expect(find.byKey(const ValueKey('text-axis-spacing')), findsNothing);
      expect(find.byKey(const ValueKey('text-variable-only')), findsOneWidget);
    });
  });

  group('Paragraph panel (frb)', () {
    testWidgets('alignment and spacing reach the layer', (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.selectedLayer.value = text;
      await mount(tester, p, const ParagraphPanelFrb());

      await tester.tap(find.byKey(const ValueKey('paragraph-align-centre')));
      await tester.pump();
      expect(text.getText()!.paragraph.align, BridgeTextAlign.centre);

      await typeInto(tester, 'paragraph-space-after', '12');
      expect(text.getText()!.paragraph.spaceAfter, 12);
    });

    testWidgets('a restyle keeps the words where they are', (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.selectedLayer.value = text;
      await mount(tester, p, const ParagraphPanelFrb());

      final before = anchorX(text);
      await tester.tap(find.byKey(const ValueKey('paragraph-align-right')));
      await tester.pump();
      final block = measureText(
        text: 'Text',
        size: 72,
        style: plainTextStyle,
        paragraph:
            plainParagraphStyle.copyWith(align: BridgeTextAlign.right),
        animated: false,
        boxed: false,
      );
      expect(anchorX(text) - before, closeTo(block.right - block.left, 12),
          reason: 'the anchor moved from the left edge to the right one');
    });
  });
}
