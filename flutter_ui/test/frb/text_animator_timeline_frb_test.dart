import 'package:lumit_flutter/panels/param_row_menu.dart';

import 'dart:io';
import 'package:lumit_flutter/panels/caption_styles.dart';
import 'package:lumit_flutter/panels/easing_editor.dart' show EasingEditor;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'dart:ui' show PointerDeviceKind;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/easing_curve.dart';
import 'package:lumit_flutter/panels/graph_editor_frb.dart' show GraphEditorFrb;
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/text_animation_presets.dart';
import 'package:lumit_flutter/panels/text_animator_rows_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/theme/theme.dart' show AnimationLevel;
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/state/timeline_columns.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Text animators in the Timeline (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      tester.view.physicalSize = const Size(1280, 700);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(1280, 700),
      ));
      await tester.pump();
    }

    Future<void> twirl(WidgetTester tester, String path) async {
      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$path')));
      await tester.pumpAndSettle();
    }

    Future<void> delete(WidgetTester tester, dynamic p) async {
      (p.uiState as LumitUiState).activePane.value = Panel.timeline.pane();
      await tester.pump();
      expect((p.uiState as LumitUiState).deleteClaim!(), isTrue);
      await tester.pumpAndSettle();
    }

    testWidgets('Cut reveals a preset range and can step through its keys',
        (tester) async {
      final p = withComp();
      final artwork = p.comp.createArtwork(
        artwork: const BridgeArtwork.title(name: 'Title'),
        span: const BridgeArtworkSpan(startFrame: 60, endFrame: 180),
      );
      final source = CompositionReference(
        internalproject: artwork.content.internalprojectId,
        internalid: artwork.content.internalcompId,
      );
      final ui = p.uiState;
      ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      ui.model.refresh();
      ui.selectTimelineClip(artwork.row, artwork.clip!);
      ui.activePane.value = Panel.cutTimeline.pane();
      ui.scrubTo(60);
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(),
        animationLevel: AnimationLevel.all,
        state: p.state,
        uiState: ui,
        size: const Size(1440, 900),
      ));
      await tester.pumpAndSettle();

      await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
      await tester.pumpAndSettle();
      final diamonds = find.byKey(ValueKey(
          'tl-keys-c:${artwork.clip}/artwork/animators/0/rangeOffset'));
      expect(diamonds, findsNothing);
      expect(addTextPreset(artwork.content, TextAnimationPreset.fadeByLetter,
          source, 8), isTrue);
      ui.model.refresh();
      await tester.pumpAndSettle();
      final lane = tester.widget<KeyLane>(diamonds);
      expect(lane.keys.map((key) => p.comp.frameAtTime(time: key.time)),
          [68, 68 + p.comp.fps().round()]);
      final next = find.byKey(const ValueKey('kf-next-tl-anim-0-rangeOffset'));
      await tester.tap(next);
      await tester.pumpAndSettle();
      expect(ui.playheadFrame.value, 68);
      await tester.tap(next);
      await tester.pumpAndSettle();
      expect(ui.playheadFrame.value, 68 + p.comp.fps().round());

      if (lane.magnet) {
        await tester.tap(find.byKey(const ValueKey('ctl-snap')));
        await tester.pumpAndSettle();
      }
      final laneBounds = tester.getRect(diamonds);
      final firstKey = Offset(
          laneBounds.left + lane.axis.xOf(68), laneBounds.center.dy);
      final drag = await tester.startGesture(firstKey, kind: PointerDeviceKind.mouse);
      for (var frame = 0; frame < 10; frame++) {
        await drag.moveBy(Offset(lane.axis.perFrame, 0));
      }
      await tester.pump();
      await drag.up();
      for (var i = 0; i < 3; i++) {
        await tester.pump(const Duration(milliseconds: 16));
        final paint = tester.widgetList<CustomPaint>(
            find.descendant(of: diamonds, matching: find.byType(CustomPaint)))
            .map((w) => w.painter).whereType<LaneKeysPainter>().single;
        expect(paint.frames.first, closeTo(78, 0.001));
        if (paint.motion != null) expect(paint.before.first, closeTo(78, 0.001));
      }
      await tester.pumpAndSettle();
      final keys = tester.widget<KeyLane>(diamonds).keys;
      expect(keys.map((key) => p.comp.frameAtTime(time: key.time)),
          [78, 68 + p.comp.fps().round()]);

      await tester.sendKeyEvent(LogicalKeyboardKey.keyP);
      await tester.pumpAndSettle();
      final position = find.byKey(const ValueKey('tl-tf-positionX'));
      final artworkRows = find.byKey(ValueKey(
          'tl-keys-prop-c:${artwork.clip}/artwork/transform/positionX'));
      expect(find.descendant(of: artworkRows, matching: position), findsOneWidget);
      expect(find.byKey(ValueKey(
          'tl-keys-prop-${artwork.row.internallayerId}/transform/positionX')),
          findsNothing);
      artwork.content.setTransform(prop: BridgeTransformProp.positionX,
          value: const BridgeScalar.static_(123));
      ui.model.refresh();
      ui.requestRevealFilter(RevealFilter.modified);
      await tester.pumpAndSettle();
      expect(find.descendant(of: artworkRows, matching: position), findsOneWidget);
    });

    testWidgets('Add animator on the Animators heading adds one by property',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.model.refresh();
      await mount(tester, p);
      final id = text.internallayerId.toString();
      await twirl(tester, id);

      // The heading is there before there is an animator, since it is how
      // the first one is made.
      final add = find.byKey(ValueKey<String>('tl-text-animate-$id/animators'));
      expect(add, findsOneWidget);
      await tester.tap(add);
      await tester.pumpAndSettle();
      await tester
          .tap(find.byKey(const ValueKey<String>('text-animate-scale')));
      await tester.pumpAndSettle();

      final animators = text.getText()!.animators;
      expect(animators, hasLength(1));
      expect(animators.single.properties, ['scale']);
      final values = textAnimatorValuesOf(animators.single, solid: false);
      expect(values, contains(TextAnimatorValue.scaleX));
      expect(values, isNot(contains(TextAnimatorValue.opacity)));
      expect(
          find.byKey(ValueKey<String>('tl-text-animator-add-$id/animators/0')),
          findsNothing,
          reason: 'the animator heading shows once Animators is open');
      await tester.tap(find.descendant(of: find.byKey(ValueKey<String>('tl-group-$id/animators')), matching: find.byType(Text)).first);
      await tester.pumpAndSettle();
      expect(
          find.byKey(ValueKey<String>('tl-text-animator-add-$id/animators/0')),
          findsOneWidget);

      await tester.tap(find.descendant(of: find.byKey(ValueKey<String>('tl-group-$id/animators/0')), matching: find.byType(Text)).first);
      await tester.pumpAndSettle();
      // Based on and Shape fold under the selector's Advanced.
      expect(find.byKey(const ValueKey<String>('tl-anim-0-basis')), findsNothing);
      await tester.tap(
          find.byKey(ValueKey<String>('tl-group-$id/animators/0/advanced')));
      await tester.pumpAndSettle();
      for (final setting in ['selector', 'basis', 'shape']) {
        expect(
            find.byKey(ValueKey<String>('tl-anim-0-$setting')), findsOneWidget,
            reason: setting);
      }
      expect(
          find.byKey(const ValueKey<String>('tl-anim-0-target')), findsNothing,
          reason: 'a Range selector has no target');

      await tester.tap(add);
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 50)));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey<String>('text-animate-preset-typeOn')),
          findsOneWidget);
    });

    testWidgets('An animator heading has its eye, solo, grip and More',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.model.refresh();
      await mount(tester, p);
      final id = text.internallayerId.toString();
      await twirl(tester, id);
      await tester.tap(find.byKey(ValueKey<String>('tl-text-animate-$id/animators')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey<String>('text-animate-scale')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey<String>('tl-text-animate-$id/animators')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey<String>('text-animate-opacity')));
      await tester.pumpAndSettle();
      await tester.tap(find.descendant(of: find.byKey(ValueKey<String>('tl-group-$id/animators')), matching: find.byType(Text)).first);
      await tester.pumpAndSettle();
      expect(text.getText()!.animators, hasLength(2));

      expect(find.byKey(const ValueKey<String>('tl-anim-grip-1')), findsOneWidget);
      // Named after what it was added for.
      expect(text.getText()!.animators.map((a) => a.name),
          ['Animator 1 (Scale)', 'Animator 2 (Opacity)']);
      final revision = p.uiState.model.heldRevision;
      await tester.tap(find.byKey(
          ValueKey<String>('tl-text-animator-more-$id/animators/0')));
      await tester.pumpAndSettle();
      await tester.tap(
          find.byKey(const ValueKey<String>('text-animator-rename-0')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('fx-rename-field')), findsOneWidget);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('fx-rename-field')), findsNothing);
      p.uiState.model.refresh();
      expect(p.uiState.model.heldRevision, revision);
      // Under an open animator, Animator amount then Link to, as in the
      // Effect controls panel; Link offset once it is linked.
      await twirl(tester, '$id/animators/0');
      final amountY = tester.getTopLeft(find.byKey(
          const ValueKey<String>('tl-anim-0-animatorAmount-label'))).dy;
      final linkY = tester.getTopLeft(find.byKey(
          const ValueKey<String>('tl-anim-0-link-label'))).dy;
      expect(linkY, greaterThan(amountY));
      expect(find.byKey(const ValueKey<String>('tl-anim-0-link-offset')),
          findsNothing);
      final linked = text.getText()!.animators;
      writeTextAnimatorList(text, [
        animatorWith(linked[0], follow: linked[1].name),
        linked[1],
      ]);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey<String>('tl-anim-0-link-offset')),
          findsOneWidget);
      writeTextAnimatorList(text, linked);
      p.uiState.model.refresh();
      await twirl(tester, '$id/animators/0');

      // Add on each animator starts in the column of Add animator.
      final addAnimator = tester.getTopLeft(
          find.byKey(ValueKey<String>('tl-text-animate-$id/animators')));
      final add0 = tester.getTopLeft(find
          .byKey(ValueKey<String>('tl-text-animator-add-$id/animators/0')));
      expect(add0.dx, closeTo(addAnimator.dx, 1));
      await tester.tap(find.byKey(const ValueKey<String>('tl-anim-eye-0')));
      await tester.pumpAndSettle();
      expect(text.getText()!.animators[0].enabled, isFalse);
      await tester.tap(find.byKey(const ValueKey<String>('tl-anim-solo-1')));
      await tester.pumpAndSettle();
      expect(text.getText()!.animators[1].solo, isTrue);

      // Animator 2 open: it stays open as it moves.
      await twirl(tester, '$id/animators/1');
      expect(p.uiState.folds.timelineOpen, contains('$id/animators/1'));

      // More: the same menu as in the Effect controls panel.
      await tester.tap(find.byKey(ValueKey<String>('tl-text-animator-more-$id/animators/1')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey<String>('text-animator-move-up-1')));
      await tester.pumpAndSettle();
      expect(text.getText()!.animators.map((a) => a.properties?.single),
          ['opacity', 'scale']);
      expect(p.uiState.folds.timelineOpen, contains('$id/animators/0'));
      expect(p.uiState.folds.timelineOpen,
          isNot(contains('$id/animators/1')));

      // The grip dropped on the other heading moves it there.
      final from = tester.getCenter(find.byKey(const ValueKey<String>('tl-anim-grip-1')));
      final to = tester.getCenter(find.byKey(const ValueKey<String>('tl-anim-grip-0')));
      final g = await tester.startGesture(from);
      await tester.pump(const Duration(milliseconds: 50));
      await g.moveTo(to);
      await tester.pump();
      await g.up();
      await tester.pumpAndSettle();
      expect(text.getText()!.animators.map((a) => a.properties?.single),
          ['scale', 'opacity']);
      // Remove on the heading.
      await tester.tap(find.byKey(
          ValueKey<String>('tl-text-animator-remove-$id/animators/1')));
      await tester.pumpAndSettle();
      expect(text.getText()!.animators.map((a) => a.properties?.single),
          ['scale']);
      // The next is numbered past the one left, never taking its name.
      await tester.tap(find.byKey(ValueKey<String>('tl-text-animate-$id/animators')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey<String>('text-animate-scale')));
      await tester.pumpAndSettle();
      final names = text.getText()!.animators.map((a) => a.name).toList();
      expect(names.toSet(), hasLength(names.length), reason: '$names');
    });

    testWidgets('easing a caption exit leaves the entrance and both durations intact',
        (tester) async {
      final p = withComp();
      final dir = Directory.systemTemp.createTempSync('lumit-exit-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final srt = File('${dir.path}/test.srt')
        ..writeAsStringSync('1\n00:00:00,000 --> 00:00:02,000\nOne\nTwo\n\n'
            '2\n00:00:03,000 --> 00:00:03,100\nShort\n');
      final text = p.comp.importCaptions(path: srt.path, name: 'Captions',
          look: captionLook(CaptionStyle.plain, height: 1080));
      final first = freshTextAnimator('Pop');
      writeTextAnimatorList(text, [
        animatorWith(first, selector: selectorWith(first.selector,
            mode: BridgeSelectorMode.captionIn, captionFrames: 15,
            shape: BridgeSelectorShape.bounce), selectors: [
          selectorWith(first.selector, mode: BridgeSelectorMode.captionOut,
              captionFrames: 10, shape: BridgeSelectorShape.custom),
        ]),
      ]);
      final ui = p.uiState;
      ui.model.refresh();
      await mount(tester, p);
      final id = text.internallayerId.toString();
      ui.scrubTo(12);
      await twirl(tester, id);
      await twirl(tester, '$id/animators');
      await twirl(tester, '$id/animators/0');
      await twirl(tester, '$id/animators/0/s1/selector');
      await tester.tap(find.byKey(const ValueKey('tl-anim-0-s1-shape-curve')));
      await tester.pumpAndSettle();
      expect(find.byType(GraphEditorFrb), findsNothing);
      final popup = find.byType(EasingEditor);
      await tester.tap(find.descendant(of: popup, matching: find.byKey(const ValueKey('easing-family-elastic'))));
      await tester.pumpAndSettle();
      await tester.tap(find.descendant(of: popup, matching: find.byKey(const ValueKey('easing-apply'))));
      await tester.pumpAndSettle();
      final edited = text.getText()!.animators.single;
      expect(edited.selector.captionFrames, 15);
      expect(edited.selector.shapeGraph, isNull);
      expect(edited.selectors.single.captionFrames, 10);
      final keys = (edited.selectors.single.shapeGraph as BridgeScalar_Keyframed).field0;
      expect(keys.first.interpOut, isA<BridgeSideInterp_Dynamic>());
      expect(ui.playheadFrame.value, 12);
      await tester.tapAt(const Offset(1250, 10));
      await tester.pumpAndSettle();
      p.state.project!.undo();
      ui.model.refresh();
      await tester.pumpAndSettle();
      expect(text.getText()!.animators.single.selectors.single.shapeGraph, isNull);
    });

    testWidgets('a selector curve survives a timeline edit and undoes independently',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      final first = freshTextAnimator('Word');
      writeTextAnimatorList(text, [
        animatorWith(first, selector: selectorWith(first.selector,
            shape: BridgeSelectorShape.custom)),
      ]);
      final ui = p.uiState;
      ui.model.refresh();
      await mount(tester, p);
      ui.scrubTo(12);
      final id = text.internallayerId.toString();
      await twirl(tester, id);
      await twirl(tester, '$id/animators');
      await twirl(tester, '$id/animators/0');
      await twirl(tester, '$id/animators/0/advanced');
      final button = find.byKey(const ValueKey('tl-anim-0-shape-curve'));
      await tester.ensureVisible(button);
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(find.byType(GraphEditorFrb), findsNothing);
      final popup = find.byType(EasingEditor);
      final curve = EasingCurve(0.25, 0, 0.75, 1);
      tester.widget<EasingEditor>(popup).onApply!(curve, EaseSides.both);
      await tester.pumpAndSettle();
      await tester.tapAt(const Offset(1250, 10));
      await tester.pumpAndSettle();
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(tester.widget<EasingEditor>(popup).initial, curve);
      await tester.tapAt(const Offset(1250, 10));
      await tester.pumpAndSettle();
      final shape = text.getText()!.animators.single.selector.shapeGraph
          as BridgeScalar_Keyframed;
      expect(shape.field0.first.time.num, 0);
      expect(shape.field0.last.time.num, shape.field0.last.time.den);
      expect(ui.playheadFrame.value, 12);
      p.state.project!.undo();
      ui.model.refresh();
      await tester.pumpAndSettle();
      expect(text.getText()!.animators.single.selector.shapeGraph, isNull);
      expect(find.byType(GraphEditorFrb), findsNothing);
    });

    testWidgets('an open animator stays open through a move and its undo',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      writeTextAnimatorList(text, [
        freshTextAnimator('Rise'),
        freshTextAnimator('Fade'),
      ]);
      p.uiState.model.refresh();
      await mount(tester, p);
      final id = text.internallayerId.toString();
      await twirl(tester, id);
      await twirl(tester, '$id/animators');
      await twirl(tester, '$id/animators/1');
      final open = p.uiState.folds.timelineOpen;
      expect(open, contains('$id/animators/1'));

      await tester.tap(find.byKey(
          ValueKey<String>('tl-text-animator-more-$id/animators/1')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey<String>('text-animator-move-up-1')));
      await tester.pumpAndSettle();
      expect(text.getText()!.animators.map((a) => a.name), ['Fade', 'Rise']);
      expect(open, contains('$id/animators/0'));
      expect(open, isNot(contains('$id/animators/1')));

      // Undo puts Fade back second, and its open row with it.
      p.state.project!.undo();
      p.uiState.model.refreshIfMoved();
      await tester.pumpAndSettle();
      expect(text.getText()!.animators.map((a) => a.name), ['Rise', 'Fade']);
      expect(open, contains('$id/animators/1'));
      expect(open, isNot(contains('$id/animators/0')));
    });

    testWidgets('Delete takes off an animator, a property, or all of them',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      final id = text.internallayerId.toString();
      final document = text.getText()!;
      BridgeTextAnimator animator(String name) => animatorWith(
            freshTextAnimator(name),
            properties: const ['opacity', 'rotation'],
            opacity: const BridgeScalar.static_(40),
            axes: const [
              BridgeAnimatorAxis(tag: 'wght', value: BridgeScalar.static_(700)),
            ],
          );
      text.setText(
        document: document.copyWith(animators: [
          animator('Animator 1'),
          animator('Animator 2'),
          animator('Animator 3'),
        ]),
      );
      p.uiState.model.refresh();
      await mount(tester, p);
      await twirl(tester, id);
      await tester.tap(find.descendant(of: find.byKey(ValueKey<String>('tl-group-$id/animators')), matching: find.byType(Text)).first);
      await tester.pumpAndSettle();
      await tester.tap(find.descendant(of: find.byKey(ValueKey<String>('tl-group-$id/animators/0')), matching: find.byType(Text)).first);
      await tester.pumpAndSettle();

      final rotation = find.byKey(const ValueKey<String>('tl-anim-0-rotation-label'));
      await tester.tap(find.descendant(of: rotation, matching: find.byType(Text)).first);
      await tester.pump();
      await delete(tester, p);
      var first = text.getText()!.animators.first;
      expect(first.properties, ['opacity']);
      expect(text.getText()!.animators, hasLength(3), reason: 'only the row');
      await tester
          .tap(find.byKey(const ValueKey<String>('tl-anim-0-axis0-remove')));
      await tester.pumpAndSettle();
      first = text.getText()!.animators.first;
      expect(first.axes, isEmpty);

      await tester.tap(find.descendant(of: find.byKey(ValueKey<String>('tl-group-$id/animators/1')), matching: find.byType(Text)).first);
      await tester.pump();
      await delete(tester, p);
      expect(text.getText()!.animators.map((a) => a.name),
          ['Animator 1', 'Animator 3']);

      await tester.tap(find.descendant(of: find.byKey(ValueKey<String>('tl-group-$id/animators')), matching: find.byType(Text)).first);
      await tester.pump();
      await delete(tester, p);
      expect(text.getText()!.animators, isEmpty);
      expect(p.comp.getLayers(), hasLength(1), reason: 'the layer stays');
    });

    testWidgets('a keyed Delay in frames reads and takes frames',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      final fps = p.comp.fps();
      BridgeKeyframe key(int frame, double frames) => BridgeKeyframe(
          time: p.comp.timeOfFrame(frame: frame),
          value: frames / fps,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear());
      final a = freshTextAnimator('A');
      writeTextAnimatorList(text, [
        animatorWith(a,
            selector: selectorWith(a.selector,
                kind: BridgeSelectorKind.stagger,
                delayFrames: true,
                delay: BridgeScalar.keyframed([key(0, 4), key(20, 8)]))),
      ]);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: AnimatorValueRow(
          comp: p.comp,
          layer: text,
          index: 0,
          animator: text.getText()!.animators.single,
          value: TextAnimatorValue.staggerDelay,
          valueColumn: const ValueColumn(100, 0),
          playheadFrame: 0,
          onSeek: (_) {},
          onChanged: () {},
        ),
      ));
      await tester.pump();
      final field = tester.widget<DragValueField>(find.byType(DragValueField));
      expect(field.value, closeTo(4, 1e-6));
      double kept() => (text.getText()!.animators.single.selector.delay
              as BridgeScalar_Keyframed)
          .field0
          .first
          .value;
      field.onChanged(6);
      expect(kept(), closeTo(6 / fps, 1e-6));
      final menu = tester.widget<ParamRowMenu>(find.byType(ParamRowMenu)).menu;
      expect(double.parse(menu.copy!()), closeTo(4, 1e-3));
      menu.paste!('12');
      expect(kept(), closeTo(12 / fps, 1e-6));
    });

    testWidgets('an expression on a number under a layer is shown, and stays',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      const code = BridgeScalar.expression(
          '40 + 2', BridgeExpressionLanguage.javaScript);
      final a = freshTextAnimator('A');
      writeTextAnimatorList(text,
          [animatorWith(a, selector: selectorWith(a.selector, end: code))]);
      const column = ValueColumn(100, 0);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: AnimatorValueRow(
          comp: p.comp,
          layer: text,
          index: 0,
          animator: text.getText()!.animators.single,
          value: TextAnimatorValue.rangeEnd,
          valueColumn: column,
          playheadFrame: 0,
          onSeek: (_) {},
          onChanged: () {},
        ),
      ));
      await tester.pump();
      expect(find.byType(DragValueField), findsNothing);
      expect(find.text('42.0'), findsOneWidget);
    });
  });
}
