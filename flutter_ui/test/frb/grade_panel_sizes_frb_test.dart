import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/widgets/curve_editor.dart';
import 'package:lumit_flutter/panels/grade_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/state/timeline_columns.dart';
import 'package:lumit_flutter/state/grade_target.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(() async {
    await initEngineForTests();
    for (final (family, file) in [
      ('Hanken Grotesk', 'HankenGrotesk-Regular.otf'),
      ('Paper Mono', 'PaperMono-Regular.otf'),
      ('Inter', 'Inter-Regular.otf'),
    ]) {
      final bytes = File('assets/fonts/$file').readAsBytesSync();
      await (FontLoader(family)
            ..addFont(Future.value(ByteData.sublistView(bytes))))
          .load();
    }
  });

  testWidgets('the Grade panel fits its contents to its shape', (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    for (var i = 0; i < 14; i++) {
      layer.addEffect(name: 'correction');
    }
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = layer
      ..setSelection([layer]);
    final grade = p.uiState.grade;
    grade.shot.value = GradeShot(layer);
    final nodes = [for (final e in layer.getEffects()) e.getInfo().id];
    addTearDown(tester.view.reset);

    Finder key(String k) => find.byKey(ValueKey<String>(k));
    Future<void> show(double width, double height) async {
      tester.view.physicalSize = Size(width, height);
      tester.view.devicePixelRatio = 1;
      await tester.pumpWidget(hostPanel(
          child: const GradePanelFrb(),
          state: p.state,
          uiState: p.uiState,
          size: Size(width, height)));
      await tester.pump();
      await tester.pump();
      expect(tester.takeException(), isNull, reason: '$width by $height');
    }

    for (final width in [300.0, 520.0, 1000.0, 1316.0]) {
      for (final n in [0, 6, 13]) {
        grade.setNode(nodes[n]);
        await show(width, 330);
        final chip = tester.getRect(key('grade-node-${n + 1}'));
        final strip = tester.getRect(find
            .ancestor(
                of: key('grade-node-1'),
                matching: find.byType(SingleChildScrollView))
            .first);
        expect(chip.left, greaterThanOrEqualTo(strip.left - 0.5),
            reason: 'node ${n + 1} at $width');
        expect(chip.right, lessThanOrEqualTo(strip.right + 0.5),
            reason: 'node ${n + 1} at $width');
      }
    }

    double top(String id) => tester.getTopLeft(key('grade-wheel-$id')).dy;
    double wide(String id) => tester.getSize(key('grade-wheel-$id')).width;
    for (final width in [900.0, 1000.0, 1704.0]) {
      await show(width, 330);
      expect(top('offset'), top('lift'), reason: 'one row at $width');
      final short = wide('lift');
      await show(width, 900);
      expect(top('gain'), greaterThan(top('lift')), reason: 'at $width');
      expect(wide('lift'), greaterThan(short), reason: 'at $width');
      expect(tester.getRect(key('grade-wheel-offset')).bottom, lessThan(900));
    }

    for (final width in [300.0, 560.0, 640.0, 900.0]) {
      await show(width, 200);
      final modes = [key('grade-wheel-mode-bars'), key('grade-wheel-mode-menu')]
          .firstWhere((f) => f.evaluate().isNotEmpty);
      final pages = [key('grade-page-curves'), key('grade-page-menu')]
          .firstWhere((f) => f.evaluate().isNotEmpty);
      expect(tester.getCenter(modes).dy,
          closeTo(tester.getCenter(pages).dy, 2),
          reason: 'at $width');
      expect(tester.getRect(key('grade-wheel-lift')).bottom, lessThan(200),
          reason: 'at $width');
    }

    grade.page.value = GradePage.curves;
    await show(1000, 420);
    expect(tester.getRect(key('grade-row-soft_low')).bottom, lessThan(420));
    await show(1000, 900);
    expect(tester.getSize(find.byType(CurveEditor)).height, greaterThan(300));
  }, skip: !engineAvailable);

  testWidgets('Layers and Graph stay in reach of the narrowest columns',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState
      ..setSelectedComp(comp)
      ..workspace.timelineColumns = {
        'version': columnsVersion,
        'hidden': ['render', 'compose', 'parent', 'timings'],
        'widths': {
          'switches': minGroupWidth(TimelineGroup.switches),
          'identity': minGroupWidth(TimelineGroup.identity),
        },
      };
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(800, 400),
    ));
    await tester.pump();
    expect(tester.takeException(), isNull);
    await tester.tap(find.byKey(const ValueKey('tl-graph')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('graph-marquee')), findsOneWidget);
  }, skip: !engineAvailable);
}
