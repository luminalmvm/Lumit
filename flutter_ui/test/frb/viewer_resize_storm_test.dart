// Dragging the Viewer's split, in the Nodes workspace, with the wireframes on.
//
// **The report.** Widening the Viewer's share of the split made the layer
// wireframe flicker over the *node graph* beside it; a moment later the editor
// froze and the process was gone. Two separate faults, and this file is about
// the first: a mark belonging to the Viewer painted outside the Viewer.
//
// The marks over the picture — wireframes, handles, mask outlines, every tool
// layer — are painters filling the stage's stack, and a painter may draw
// wherever it likes. A `Stack` does not stop it: the clip a stack carries is
// applied only when a *positioned child* is measured overflowing, which a
// `Positioned.fill` painter never is. So the only thing that ever kept those
// marks inside the panel was the rounded-tile wrapper the Round theme shape
// puts round the picture — and under Sharp there was nothing at all. That is a
// guarantee resting on a coincidence, which is what the test here ends.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/theme/theme.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('The Viewer stage during a split drag (frb)', () {
    ({LumitState state, LumitUiState uiState}) selected() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      return (state: p.state, uiState: p.uiState);
    }

    Widget host(
      ({LumitState state, LumitUiState uiState}) p, {
      required double width,
      required ThemeShape shape,
    }) =>
        hostPanel(
          child: SizedBox(
            width: width,
            height: 600,
            child: const ViewerPanelFrb(),
          ),
          state: p.state,
          uiState: p.uiState,
          size: Size(width, 600),
          shape: shape,
        );

    testWidgets('the stage clips its marks to the Viewer', (tester) async {
      await tester.pumpWidget(
        host(selected(), width: 900, shape: ThemeShape.studio),
      );
      await tester.pump(const Duration(milliseconds: 16));
      expect(
        find.descendant(
          of: find.byType(ViewerStage),
          matching: find.byType(ClipRect),
        ),
        findsWidgets,
      );
    });
  }, skip: !engineAvailable);
}
