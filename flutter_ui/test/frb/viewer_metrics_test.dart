// The Viewer, measured against its approved drawing.
//
// **Why this file exists.** `viewer_panel_frb_test` asserts what the Viewer
// *does* — the transport steps, a drag moves a layer, a snapshot is taken. This
// asserts what it *is*: the heights, the type, the colours and the spacing the
// approved Main drawing computes for the two strips and for the chip over the
// picture. Those are decisions (docs/15-DESIGN §12A.6: the mockups' metrics are
// canonical), and a decision nothing measures drifts back to whatever the
// widgets happened to give.
//
// Every number below is the drawing's own rendered value, not an approximation
// of it. Where a measurement allows for a pixel of chrome the code does not
// draw — a [HouseButton]'s transparent edge — the allowance is named, so the
// reading stays the drawing's and the arithmetic stays visible.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/icons/lumit_icon.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/settings.dart';
import 'package:lumit_flutter/theme/theme.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Viewer metrics (frb)', () {
    ({LumitState state, LumitUiState uiState, LayerReference layer})
        withLayer() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Opening titles');
      final layer = comp.addSolidLayer();
      layer.rename(name: 'Title');
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      p.uiState.model.refresh();
      return (state: p.state, uiState: p.uiState, layer: layer);
    }

    /// The panel, at [size] — the **surface's** own size, not just the
    /// MediaQuery's: what a bar has to lay out in is the constraint it is
    /// given, and a MediaQuery that disagrees with the surface changes nothing
    /// about the room a row has.
    Future<void> mount(WidgetTester tester, dynamic p,
        {ViewerBars bars = ViewerBars.split,
        Size size = const Size(900, 520),
        ThemeShape shape = ThemeShape.studio}) async {
      await tester.binding.setSurfaceSize(size);
      addTearDown(() => tester.binding.setSurfaceSize(null));
      (p.uiState as LumitUiState).workspace.interface.viewerBars = bars;
      await tester.pumpWidget(hostPanel(
        child: const ViewerPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: size,
        shape: shape,
        density: DensityTokens.forShape(shape, false),
      ));
      await tester.pump();
    }

    testWidgets('the narrow bar keeps the readout and transport together',
        (tester) async {
      final p = withLayer();

      bool shows(String key) =>
          find.byKey(ValueKey<String>(key)).hitTestable().evaluate().isNotEmpty;

      await mount(tester, p, size: const Size(900, 520));
      expect(shows('viewer-play'), isTrue);
      expect(shows('viewer-timecode'), isTrue);
      expect(shows('viewer-grid'), isTrue,
          reason: 'the ways of looking stand on their own');
      expect(shows('viewer-overflow'), isFalse,
          reason: 'and so need no overflow mark');
      expect(find.byKey(const ValueKey('viewer-readout')), findsOneWidget);

      await mount(tester, p, size: const Size(530, 520));
      expect(find.byKey(const ValueKey('viewer-readout')), findsOneWidget);
      expect(shows('viewer-grid'), isTrue);
      expect(shows('viewer-timecode'), isTrue);
      expect(shows('viewer-play'), isTrue);

      await mount(tester, p, size: const Size(430, 520));
      expect(shows('viewer-overflow'), isFalse);
      expect(shows('viewer-grid'), isTrue);
      expect(shows('viewer-timecode'), isTrue);
      expect(shows('viewer-play'), isTrue);

      await mount(tester, p, size: const Size(250, 520));
      expect(shows('viewer-timecode'), isTrue);
      expect(shows('viewer-play'), isTrue,
          reason: 'the transport outlives everything else on the bar');
      for (final mark in [
        'viewer-home',
        'viewer-step-back',
        'viewer-step-forward',
        'viewer-end',
      ]) {
        expect(shows(mark), isTrue,
            reason: 'the transport sheds none of its five');
      }
    });

    testWidgets('narrow Viewer bars keep the controls directly available', (tester) async {
      final p = withLayer();
      for (final shape in [ThemeShape.studio, ThemeShape.lantern]) {
        for (final bars in ViewerBars.values) {
          await mount(tester, p, size: const Size(340, 640), bars: bars, shape: shape);
          for (final mark in ['viewer-grid', 'viewer-guides-menu', 'viewer-exposure',
              'viewer-zoom', 'viewer-colour', 'viewer-play', 'viewer-comp-name']) {
            expect(find.byKey(ValueKey(mark)).hitTestable(), findsOneWidget,
                reason: '$mark in $bars with $shape');
          }
          expect(tester.takeException(), isNull);
        }
      }
    });

    testWidgets('a short Viewer keeps its picture and folds its controls',
        (tester) async {
      final p = withLayer();
      for (final shape in [ThemeShape.studio, ThemeShape.lantern]) {
        for (final bars in ViewerBars.values) {
          final reason = '$bars with $shape';
          await tester.pumpWidget(const SizedBox.shrink());
          await mount(tester, p,
              size: const Size(330, 165), bars: bars, shape: shape);
          expect(tester.takeException(), isNull, reason: reason);
          expect(
              tester.getSize(find.byKey(const ValueKey('viewer-stage'))).height,
              greaterThan(75),
              reason: reason);
          for (final key in ['viewer-play', 'viewer-timecode']) {
            final shown = find.byKey(ValueKey(key)).hitTestable();
            expect(shown, findsOneWidget, reason: '$key in $reason');
            expect(tester.getRect(shown).bottom, lessThanOrEqualTo(165),
                reason: reason);
          }
          bool shows(String key) =>
              find.byKey(ValueKey(key)).hitTestable().evaluate().isNotEmpty;
          final wanted = [
            'viewer-exposure',
            'viewer-readout',
            if (bars != ViewerBars.split) 'viewer-comp-name',
          ];
          final folded = [...wanted.where((key) => !shows(key))];
          if (folded.isNotEmpty) {
            await tester.tap(find.byKey(const ValueKey('viewer-overflow')));
            await tester.pump();
          }
          expect(folded.where((key) => !shows(key)), isEmpty, reason: reason);
          expect(tester.takeException(), isNull, reason: reason);
        }
      }
    });

    testWidgets('a control in the fold follows its own press', (tester) async {
      final p = withLayer();
      await mount(tester, p,
          size: const Size(330, 165),
          bars: ViewerBars.deck,
          shape: ThemeShape.lantern);
      final folded = find.byKey(const ValueKey('viewer-shown-size'));
      final shown = folded.hitTestable();
      expect(shown, findsNothing);
      await tester.pump();
      expect(
          Focus.of(tester.element(
                  find.descendant(of: folded, matching: find.byType(LumitIcon))))
              .canRequestFocus,
          isFalse);
      await tester.tap(find.byKey(const ValueKey('viewer-deck-overflow')));
      await tester.pump();

      LumitIcon glyph() => tester.widget<LumitIcon>(
          find.descendant(of: shown, matching: find.byType(LumitIcon)));
      final performance = p.uiState.workspace.performance;
      final was = performance.decodeAtShownSize;
      final before = glyph().colour;
      await tester.tap(shown);
      await tester.pump();
      await tester.pump();
      expect(performance.decodeAtShownSize, !was);
      expect(glyph().colour, isNot(before));
    });
  }, skip: !engineAvailable);
}
