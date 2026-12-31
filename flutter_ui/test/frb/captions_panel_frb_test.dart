import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/caption_styles.dart';
import 'package:lumit_flutter/panels/captions_panel_frb.dart';
import 'package:lumit_flutter/panels/text_animator_rows_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/state/timecode.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Captions', () {
    test('a saved style keeps the whole look', () async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addTextLayer();
      final fresh = freshTextAnimator('Pop');
      final plain = layer.getText()!;
      layer.setText(
        document: plain.copyWith(
          style: plain.style.copyWith(
            script: BridgeScript.superscript,
            axes: const [BridgeFontAxisValue(tag: 'wght', value: 640)],
            axisSpacing: BridgeAxisSpacing.perCharacter,
          ),
          animators: [
            animatorWith(
              fresh,
              enabled: false,
              solo: true,
              follow: 'Other',
              followOffset: 0.25,
              selector: selectorWith(fresh.selector,
                  kind: BridgeSelectorKind.stagger,
                  order: BridgeStaggerOrder.random,
                  seed: 7),
              selectors: [
                selectorWith(freshSelector(),
                    kind: BridgeSelectorKind.wiggly,
                    combine: BridgeSelectorCombine.difference,
                    invert: true,
                    wiggles: const BridgeScalar.static_(4)),
              ],
              axes: const [
                BridgeAnimatorAxis(
                    tag: 'wght', value: BridgeScalar.static_(120)),
              ],
            ),
          ],
        ),
      );
      final workspace = p.uiState.workspace;
      final was = workspace.captionStyles;
      addTearDown(() => workspace.setCaptionStyles(was));
      await saveCaptionStyle(workspace, 'Mine', layer);
      final look = savedCaptionStyles(workspace)
          .singleWhere((style) => style.name == 'Mine')
          .look;
      expect(look.style.script, BridgeScript.superscript);
      expect(look.style.axes,
          const [BridgeFontAxisValue(tag: 'wght', value: 640)]);
      expect(look.style.axisSpacing, BridgeAxisSpacing.perCharacter);
      final kept = look.animators.single, had = layer.getText()!.animators.single;
      expect(kept.selector.kind, BridgeSelectorKind.stagger);
      expect(kept.selector.order, BridgeStaggerOrder.random);
      expect(kept.selector.seed, 7);
      expect(kept.selectors.single.kind, BridgeSelectorKind.wiggly);
      expect(kept.selectors.single.combine, BridgeSelectorCombine.difference);
      expect(kept.selectors.single.invert, isTrue);
      expect(kept.selectors.single.wiggles, const BridgeScalar.static_(4));
      expect(kept.axes, had.axes);
      expect((kept.enabled, kept.solo, kept.follow, kept.followOffset),
          (false, true, 'Other', 0.25));
    });

    for (final (name, ends, from, to, typed) in [
      ('slowed', (0.0, 5.0), '00:00:01:00', '00:00:04:00', '00:00:02:00'),
      ('reversed', (10.0, 0.0), '00:00:08:01', '00:00:09:31', '00:00:09:00'),
    ]) {
      testWidgets('captions in a $name group follow the ruler',
          (tester) async {
        final p = freshProject();
        final comp = p.state.project!.newComposition(name: 'Scene');
        p.uiState.setSelectedComp(comp);
        final dir = Directory.systemTemp.createTempSync('lumit-captions-');
        addTearDown(() => dir.deleteSync(recursive: true));
        final srt = File('${dir.path}/captions.srt')
          ..writeAsStringSync('1\n00:00:00,500 --> 00:00:02,000\nOne\n\n'
              '2\n00:00:02,500 --> 00:00:04,000\nTwo\n');
        final layer = comp.importCaptions(
            path: srt.path,
            name: 'Captions',
            look: captionLook(CaptionStyle.plain, height: 1080));
        final group = comp.createLayerGroup(name: 'Group');
        comp.moveGroupEntries(
            entries: [layer.internallayerId],
            target: group,
            drop: BridgeGroupDrop.inside);
        const linear = BridgeSideInterp.linear();
        comp.setGroupRetime(
            group: group,
            enabled: true,
            value: BridgeScalar.keyframed([
              for (final (second, value) in [(0, ends.$1), (10, ends.$2)])
                BridgeKeyframe(
                    time: BridgeRational(num: second, den: 1),
                    value: value,
                    interpIn: linear,
                    interpOut: linear),
            ]));
        clearGroupClocks();
        p.uiState.model.refresh();
        p.uiState.selectedLayer.value = layer;
        const size = Size(900, 500);
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(hostPanel(
            size: size,
            state: p.state,
            uiState: p.uiState,
            child: const CaptionsPanelFrb()));
        await tester.pump();
        String shown(String key) =>
            tester.widget<Text>(find.byKey(ValueKey<String>(key))).data!;
        expect((shown('caption-in-0'), shown('caption-out-0')), (from, to));
        await tester.tap(find.byKey(const ValueKey('caption-row-0')));
        await tester.pump(const Duration(milliseconds: 400));
        final (n, d) = p.uiState.model.fpsExact;
        expect(timecodeOfRate(p.uiState.playheadFrame.value, n, d), from);

        await tester.tap(find.byKey(const ValueKey('caption-in-0')));
        await tester.pump(const Duration(milliseconds: 50));
        await tester.tap(find.byKey(const ValueKey('caption-in-0')));
        await tester.pump(const Duration(milliseconds: 400));
        await tester.enterText(
            find.byKey(const ValueKey('caption-timing')), typed);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pump(const Duration(milliseconds: 400));
        expect((shown('caption-in-0'), shown('caption-out-0')), (typed, to));
      });
    }

    testWidgets('Replace moves on, and Cut leaves the layer', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      final dir = Directory.systemTemp.createTempSync('lumit-captions-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final srt = File('${dir.path}/captions.srt')
        ..writeAsStringSync('1\n00:00:00,500 --> 00:00:02,000\n'
            'One cat and a cat\n\n'
            '2\n00:00:02,500 --> 00:00:04,000\nA cat again\n');
      final layer = comp.importCaptions(
          path: srt.path,
          name: 'Captions',
          look: captionLook(CaptionStyle.plain, height: 1080));
      p.uiState.model.refresh();
      p.uiState.selectedLayer.value = layer;
      p.uiState.activePane.value = Panel.captions.pane();
      const size = Size(900, 500);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
          size: size,
          state: p.state,
          uiState: p.uiState,
          child: const CaptionsPanelFrb()));
      await tester.pump();
      List<String> texts() => [for (final c in layer.captions()!.cues) c.text];

      await tester.tap(find.byKey(const ValueKey('captions-replace-toggle')));
      await tester.pump();
      await tester.enterText(find.byKey(const ValueKey('captions-find')), 'cat');
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.numpadEnter);
      await tester.pump();
      expect(p.uiState.captionSelection.cues, isNotEmpty);
      p.uiState.captionSelection.choose(null, {});
      await tester.enterText(
          find.byKey(const ValueKey('captions-replace-with')), 'cats');
      await tester.pump();
      for (var i = 0; i < 3; i++) {
        await tester.tap(find.byKey(const ValueKey('captions-replace-one')));
        await tester.pump();
      }
      expect(texts(), ['One cats and a cats', 'A cats again']);

      await tester.tap(
          find.byKey(ValueKey('caption-row-${layer.captions()!.cues.last.index}')));
      await tester.pump(const Duration(milliseconds: 400));
      FocusManager.instance.primaryFocus?.unfocus();
      layer.removeCues(cues: [layer.captions()!.cues.last.index]);
      p.state.notifyDocumentChanged();
      p.uiState.model.refresh();
      await tester.pump(const Duration(milliseconds: 200));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shift);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shift);
      await tester.pump();
      expect(p.uiState.captionSelection.cues,
          {layer.captions()!.cues.single.index});

      expect(cutSelectionFrb(p.state, p.uiState), isTrue);
      expect(layer.captions()?.cues ?? [], isEmpty);
      expect(comp.getLayers(), hasLength(1));
    });

    testWidgets('an open box keeps to its caption while others edit the list',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      final dir = Directory.systemTemp.createTempSync('lumit-captions-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final srt = File('${dir.path}/captions.srt')
        ..writeAsStringSync([
          for (final (i, line) in ['One', 'Two', 'Three', 'Four'].indexed)
            '${i + 1}\n00:00:0$i,000 --> 00:00:0$i,900\n$line\n',
        ].join('\n'));
      final layer = comp.importCaptions(
          path: srt.path,
          name: 'Captions',
          look: captionLook(CaptionStyle.plain, height: 1080));
      p.uiState.model.refresh();
      p.uiState.selectedLayer.value = layer;
      p.uiState.activePane.value = Panel.captions.pane();
      const size = Size(900, 500);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
          size: size,
          state: p.state,
          uiState: p.uiState,
          child: const CaptionsPanelFrb()));
      await tester.pump();
      List<String> texts() => [for (final c in layer.captions()!.cues) c.text];
      Future<void> theirs(void Function() edit) async {
        edit();
        p.state.notifyDocumentChanged();
        p.uiState.captionTracks.reread(layer);
        p.uiState.model.refresh();
        await tester.pump(const Duration(milliseconds: 400));
      }

      final box = find.byKey(const ValueKey('caption-typing'));
      Future<void> type(int cue, String text) async {
        p.uiState.captionSelection.choose(layer.internallayerId, {cue});
        FocusManager.instance.primaryFocus?.unfocus();
        await tester.pump();
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.pump();
        await tester.enterText(box, text);
        await tester.pump();
      }

      await type(2, 'Third');
      await theirs(() => layer.removeCues(cues: [0]));
      expect(p.uiState.captionSelection.cues, {1});
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(texts(), ['Two', 'Third', 'Four']);

      await type(1, 'Third again');
      await theirs(() => layer.setCueText(cue: 1, text: 'Three'));
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(texts(), ['Two', 'Three', 'Four']);
      expect(p.state.notice.value?.message, l10n.speechWordsChanged);

      await type(1, 'Gone');
      await theirs(() => layer.removeCues(cues: [1]));
      expect(box, findsNothing);
      expect(texts(), ['Two', 'Four']);

      p.uiState.captionSelection.choose(layer.internallayerId, {1});
      p.uiState.setSelectedComp(p.state.project!.newComposition(name: 'Away'));
      await tester.pump();
      await theirs(() => layer.removeCues(cues: [0]));
      p.uiState.setSelectedComp(comp);
      p.uiState.model.refresh();
      await tester.pump(const Duration(milliseconds: 400));
      expect(p.uiState.captionSelection.cues, {0});
    });
  }, skip: !engineAvailable);
}
