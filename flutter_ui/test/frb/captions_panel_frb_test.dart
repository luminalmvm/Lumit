import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/caption_styles.dart';
import 'package:lumit_flutter/panels/preset_library.dart';
import 'package:lumit_flutter/panels/preset_actions.dart';
import 'package:lumit_flutter/panels/captions_panel_frb.dart';
import 'package:lumit_flutter/panels/effects_presets_panel_frb.dart'
    show TextStylePicker;
import 'package:lumit_flutter/panels/text_animator_rows_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/assets/style.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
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
            emojiFamily: 'Noto Color Emoji',
            script: BridgeScript.superscript,
            axes: const [BridgeFontAxisValue(tag: 'wght', value: 640)],
            axisSpacing: BridgeAxisSpacing.perCharacter,
          ),
          paragraph: plain.paragraph.copyWith(
            indentFirst: 6,
            spaceBefore: 12,
            justify: true,
            vertical: BridgeVerticalAlign.middle,
            boxWidth: 140,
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
      final ui = p.uiState;
      ui.setSelectedComp(comp);
      final workspace = ui.workspace;
      final style = await encodeTextStyle(layer.getText()!);
      workspace.pendingCaptionStyles = [
        {'name': 'Mine', 'single': true, ...style}
      ];
      workspace.captionSettings['style'] = 'saved:Mine';
      final library = await PresetLibrary.read(p.uiState, refresh: true);
      final saved = library.textStyles.singleWhere((s) => s.name == 'Mine');
      final file = File(saved.path!);
      addTearDown(() async {
        if (await file.exists()) await file.delete();
      });
      expect(workspace.pendingCaptionStyles, isEmpty);
      expect(workspace.captionSettings['style'], saved.id);
      expect(saved.data!['style'].containsKey('single'), isFalse);
      final look = await saved.textStyle(1080);
      expect(look.style.emojiFamily, 'Noto Color Emoji');
      expect(look.paragraph.vertical, BridgeVerticalAlign.middle);
      expect(look.paragraph.justify, isTrue);
      expect(look.paragraph.indentFirst, 6);
      expect(look.paragraph.spaceBefore, 12);
      expect(look.paragraph.boxWidth, isNull);
      expect(look.style.script, BridgeScript.superscript);
      expect(look.style.axes,
          const [BridgeFontAxisValue(tag: 'wght', value: 640)]);
      expect(look.style.axisSpacing, BridgeAxisSpacing.perCharacter);
      final kept = look.animators.single,
          had = layer.getText()!.animators.single;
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

      final fileSrt = File('${file.parent.path}/timed.srt')
        ..writeAsStringSync('1\n00:00:00,500 --> 00:00:02,000\nFirst words\n\n'
            '2\n00:00:02,500 --> 00:00:04,000\nMore words\n');
      addTearDown(fileSrt.delete);
      final track = comp.importCaptions(
          path: fileSrt.path,
          name: 'Captions',
          look: captionLook(CaptionStyle.plain, height: 1080));
      final before = track.captions()!;
      final clips = before.cues.map((cue) => cue.clip!).toList();
      BridgeTextDocument text(int i) => comp
          .artworkLayer(layer: track.internallayerId, clip: clips[i])!
          .getText()!;
      final first =
          comp.artworkLayer(layer: track.internallayerId, clip: clips.first)!;
      first.setText(document: text(0).copyWith(size: 77));
      ui.model.refresh();
      final large = chosenTextPreset(library.textStyles, 'oneWord');
      expect(
          await applyLibraryPreset(p.state, ui, large,
              target: (layer: track, clip: null)),
          isTrue);
      expect(text(0).size, 77);
      expect(text(1).size, track.getText()!.size);
      final sized = track.getText()!;
      track.setText(
          document: sized.copyWith(
              style: sized.style.copyWith(features: const ['ss01'])));
      expect(text(1).style.features, ['ss01']);
      ui.model.refresh();
      final fromTrack = track.getText()!;
      final width = text(1).paragraph.boxWidth;
      ui.selectTimelineClips(clips.map((id) => id.toString()).toSet(),
          primary: clips.first.toString());
      expect(await applyLibraryPreset(p.state, ui, saved), isTrue);
      expect(track.getText()!.size, fromTrack.size);
      for (var i = 0; i < clips.length; i++) {
        expect(text(i).text, i == 0 ? 'First words' : 'More words');
        expect(text(i).size, look.size);
        expect(text(i).paragraph.boxWidth, width);
        expect(text(i).animators.single.follow, 'Other');
      }
      final after = track.captions()!;
      expect(after.limits, before.limits);
      expect(after.cues.expand((c) => c.words.map((w) => (w.start, w.end))),
          before.cues.expand((c) => c.words.map((w) => (w.start, w.end))));
      p.state.project!.undo();
      expect(text(0).size, 77);
      expect(text(1).size, fromTrack.size);
      final imported = comp.importCaptions(
          path: fileSrt.path, name: 'Styled captions', look: look);
      final paragraph = imported.getText()!.paragraph;
      expect(paragraph.align, look.paragraph.align);
      expect(paragraph.vertical, BridgeVerticalAlign.middle);
    });

    test('text presets place titles and captions without changing the dialogue',
        () async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newComposition(name: 'Scene');
      final ui = p.uiState;
      ui.setSelectedComp(comp);
      final source = comp.addTextLayer();
      final look = captionLook(CaptionStyle.pop, height: 1080);
      source.setText(
          document: look.copyWith(
        text: 'Original',
        paragraph: look.paragraph.copyWith(boxWidth: 700, boxHeight: 190),
      ));
      const edge = BridgeEffectValue.float(BridgeScalar.static_(12));
      final crop = source.stageTransformCrop();
      crop.setValue(id: 'left', value: edge);
      source.adoptTransformCrop(crop: crop);
      final keys = BridgeScalar.keyframed([
        for (final frame in [5, 25])
          BridgeKeyframe(
            time: comp.timeOfFrame(frame: frame),
            value: 700.0 + frame,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
      ]);
      source.setTransforms(props: const [
        BridgeTransformProp.anchorX,
        BridgeTransformProp.positionX,
        BridgeTransformProp.scaleY,
        BridgeTransformProp.rotation,
        BridgeTransformProp.opacity,
      ], values: [
        const BridgeScalar.static_(350),
        keys,
        const BridgeScalar.static_(95),
        const BridgeScalar.static_(12),
        const BridgeScalar.static_(80),
      ]);
      final saved = source.saveTextPlacement();
      final style = await encodeTextStyle(source.getText()!,
          appearance: false, animators: false, placement: saved);
      final preset = LibraryPreset('Placement', 'placed', PresetKind.text,
          data: {'style': style});
      final file = File.fromUri(
          (await Directory.systemTemp.createTemp()).uri.resolve('test.srt'));
      addTearDown(() async {
        await file.delete();
        await file.parent.delete();
      });
      file.writeAsStringSync('1\n00:00:00,500 --> 00:00:02,000\nFirst words\n\n'
          '2\n00:00:02,500 --> 00:00:04,000\nMore words\n');
      final track = comp.importCaptions(
          path: file.path,
          name: 'Dialogue',
          look: captionLook(CaptionStyle.highlight, height: 1080));
      final before = track.captions()!;
      final clip = before.cues.first.clip!;
      LayerReference first() =>
          comp.artworkLayer(layer: track.internallayerId, clip: clip)!;
      final original = first().getText()!;
      final trackTransform = track.getTransform();
      ui.model.refresh();
      expect(
          await applyLibraryPreset(p.state, ui, preset,
              target: (layer: track, clip: clip)),
          isTrue);
      final title = first();
      expect(title.getText()!.text, original.text);
      expect(await encodeTextStyle(title.getText()!),
          await encodeTextStyle(original));
      expect(title.getText()!.paragraph.boxWidth, 700);
      expect(title.getTransform(), source.getTransform());
      expect(title.getEffects().single.getValue(id: 'left'), edge);
      expect(track.getTransform(), trackTransform);
      expect(track.captions()!.cues.first.words, before.cues.first.words);
      project.undo();
      expect(first().getEffects(), isEmpty);
      expect(first().getText()!.paragraph, original.paragraph);

      track.setTransform(
          prop: BridgeTransformProp.positionY,
          value: const BridgeScalar.static_(360));
      final sharedLook = track.getText()!;
      final shared = track.saveTextPlacement();
      ui.model.refresh();
      expect(
          await applyLibraryPreset(p.state, ui, preset,
              target: (layer: track, clip: null)),
          isTrue);
      double number(BridgeScalar s) => (s as BridgeScalar_Static).field0;
      final native = first().getTransform();
      expect(
          number(track.getTransform().anchorX) +
              number(native.anchorX) -
              number(native.positionX),
          closeTo(350, .001));
      final target = project.newComposition(name: 'Smaller');
      final old = comp.getSettings();
      target.setSettings(
          settings: BridgeCompSettings(
        name: 'Smaller',
        width: old.width ~/ 2,
        height: old.height ~/ 2,
        fpsNum: old.fpsNum,
        fpsDen: old.fpsDen,
        duration: old.duration,
        background: old.background,
        shutterAngle: old.shutterAngle,
        motionBlurSamples: old.motionBlurSamples,
        motionBlurLimit: old.motionBlurLimit,
      ));
      final created = target.importCaptions(
          path: file.path,
          name: 'Dialogue',
          look: sharedLook,
          placement: shared);
      expect(created.getTransform().positionY, const BridgeScalar.static_(180));
      expect(created.getText()!.paragraph.boxHeight,
          sharedLook.paragraph.boxHeight! / 2);
      final individual = target.importCaptions(
          path: file.path, name: 'Titles', look: look, placement: saved);
      for (final cue in individual.captions()!.cues) {
        final layer = target.artworkLayer(
            layer: individual.internallayerId, clip: cue.clip!)!;
        final transform = layer.getTransform();
        expect(
            (transform.positionX as BridgeScalar_Keyframed)
                .field0
                .map((k) => k.value),
            [352.5, 362.5]);
        expect(transform.anchorX, const BridgeScalar.static_(175));
        expect(layer.getText()!.paragraph.boxWidth, 350);
        expect(layer.getEffects().single.getValue(id: 'left'), edge);
      }
    });

    for (final (name, ends, from, to, typed) in [
      ('slowed', (0.0, 5.0), '00:00:01:00', '00:00:04:00', '00:00:02:00'),
      ('reversed', (10.0, 0.0), '00:00:08:01', '00:00:09:31', '00:00:09:00'),
    ]) {
      testWidgets('captions in a $name group follow the ruler', (tester) async {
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
      await tester.enterText(
          find.byKey(const ValueKey('captions-find')), 'cat');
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

      await tester.tap(find
          .byKey(ValueKey('caption-row-${layer.captions()!.cues.last.index}')));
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

    testWidgets('a saved style leaves the built-in ones in sight',
        (tester) async {
      final p = freshProject();
      final styles =
          (await tester.runAsync(() => textPresets(p.state, p.uiState)))!;
      p.uiState.workspace.presetBrowser['preview'] = false;
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: Center(
          child: SizedBox(
            width: 340,
            child: TextStylePicker(
                ui: p.uiState,
                items: [
                  const LibraryPreset('Mine', 'item:mine', PresetKind.text),
                  ...styles
                ],
                selected: styles.first.id,
                onPick: (_) {},
                onBrowse: () {}),
          ),
        ),
      ));
      await tester.pump();
      for (final style in styles.where((s) => s.builtIn)) {
        expect(find.byKey(ValueKey('caption-style-${style.id}')).hitTestable(),
            findsOneWidget,
            reason: style.name);
      }
    });
  }, skip: !engineAvailable);
}
