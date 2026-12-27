import 'package:lumit_flutter/src/rust/api/presets/preview.dart';
import 'package:lumit_flutter/panels/preset_actions.dart';
import 'package:lumit_flutter/panels/preset_library.dart';
import 'package:lumit_flutter/panels/cut_kinds.dart';
import 'package:lumit_flutter/panels/transition_lane.dart';
import 'package:lumit_flutter/main.dart';
import 'package:uuid/uuid.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'frb_test_support.dart';
import 'test_signal.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);
  setUpAll(initTestSignals);
  tearDownAll(removeTestSignals);
  test('changing a picture transition preserves a linked audio edit', () async {
    final session = freshProject();
    final project = session.state.project!, ui = session.uiState;
    final source = project.newComposition(name: 'Source');
    source.addFootageLayer(footage: project.importFootage(path: toneWavFile()));
    final comp = project.newComposition(name: 'Programme');
    final video = comp.addPrecompLayer(comp: source);
    final audio = comp.getLayers().singleWhere((layer) => layer != video);
    final cut = video.getClips().single.endFrame ~/ 2;
    expect(comp.cutRazor(layers: [video], atFrame: cut, linked: true),
        BridgeCutResult.done);
    final shot = video.getClips().singleWhere((c) => c.startFrame == cut);
    final sound = audio.getClips().singleWhere((c) => c.startFrame == cut);
    expect(shot.link, isNotNull);
    expect(sound.link, shot.link);
    ui.setSelectedComp(comp);
    ui.cutLinked.value = true;
    ui.model.refresh();
    final wipe = LibraryPreset('Linear wipe', 'wipe', PresetKind.transitions,
        builtIn: true, data: const {'match': 'linear_wipe', 'frames': 4});
    for (final frames in [0, 2]) {
      if (frames > 0) {
        expect(
            ui.commitClipEdit(sizeClipTransition(
                clip: sound.id, endEdge: false, frames: frames)),
            isTrue);
        ui.model.refresh();
      }
      final before = audio.getClips();
      expect(before.first.endFrame - before.last.startFrame, frames);
      void checkAudio() {
        final after = audio.getClips();
        expect(after, hasLength(before.length));
        for (final (i, c) in before.indexed) {
          expect(after[i].placeStart, c.placeStart);
          expect(after[i].placeDuration, c.placeDuration);
          expect(after[i].sourceIn, c.sourceIn);
          expect(after[i].sourceOut, c.sourceOut);
          expect(after[i].fadeIn.seconds, c.fadeIn.seconds);
          expect(after[i].fadeOut.seconds, c.fadeOut.seconds);
        }
      }

      expect(
          await applyLibraryPreset(session.state, ui, wipe,
              target: (layer: video, clip: shot.id), frame: cut),
          isTrue);
      ui.model.refresh();
      checkAudio();
      expect(
          ui.commitClipEdit(
              sizeClipTransition(clip: shot.id, endEdge: false, frames: 6)),
          isTrue);
      ui.model.refresh();
      checkAudio();
      ui.cutOverlap.value = (layer: video, clip: shot.id, edge: null);
      expect(removeTransition(ui), isTrue);
      ui.model.refresh();
      expect(video.getClips().where((c) => c.transition != null), isEmpty);
      checkAudio();
    }
  }, skip: !engineAvailable);
  testWidgets(
      'a title wipes from transparent through a partial picture to the whole title',
      (tester) async {
    await tester.runAsync(() async {
      final stage = await presetStage();
      try {
        final comp = await stage.scene(kind: PresetScene.text);
        final layer = comp.getLayers().single;
        final clip = layer.getClips().first;
        final counts = <int>[];
        expect(
            comp.cutSetTransition(
                clip: clip.id,
                endEdge: false,
                frames: 22,
                kind: 'linear_wipe',
                linked: false),
            BridgeCutResult.done);
        for (final time in [0, 11, 26]) {
          final image = await presetImage(
              key: const Uuid().v4(), frame: time, edge: 640, scene: comp);
          if (image == null) return;
          final alpha = image.rgba;
          int count = 0;
          for (int i = 3; i < alpha.length; i += 4) {
            if (alpha[i] > 0) count++;
          }
          counts.add(count);
        }
        expect(counts[0], 0);
        expect(counts[1], greaterThan(0));
        expect(counts[2], greaterThan(counts[1]));
      } finally {
        stage.dispose();
      }
    });
  }, skip: !engineAvailable);
  testWidgets('a transition preview uses the same overlap and both pictures',
      (tester) async {
    await tester.runAsync(() async {
      final stage = await presetStage();
      final comp = await stage.scene(kind: PresetScene.transition);
      final app = LumitState()..project = stage.handle();
      final ui = LumitUiState.preset(app, comp, 30);
      try {
        final layer = comp.getLayers().single;
        final before = layer.getClips();
        expect(before, hasLength(2));
        final item = LibraryPreset(
            'Linear wipe', 'wipe', PresetKind.transitions,
            builtIn: true, data: const {'match': 'linear_wipe'});
        final applied = await applyLibraryPreset(app, ui, item,
            previewTargets: [(layer: layer, clip: before.last.id)]);
        expect(applied, isTrue);
        final clips = layer.getClips();
        expect(clips.last.transition, 'linear_wipe');
        expect(clips.first.endFrame - clips.last.startFrame, 30);
        final frames = <List<int>>[];
        for (final time in [2, 30, 58]) {
          final rendered = await presetImage(
              key: const Uuid().v4(), frame: time, edge: 192, scene: comp);
          if (rendered != null) frames.add(rendered.rgba);
        }
        if (frames.length == 3) {
          expect(frames[1], isNot(orderedEquals(frames.first)));
          expect(frames[1], isNot(orderedEquals(frames.last)));
        }
      } finally {
        ui.dispose();
        app.dispose();
        stage.dispose();
      }
    });
  }, skip: !engineAvailable);
  test(
      'Splitting keeps both outer transitions, and replacing a cut preserves the overlap',
      () {
    final project = freshProject().state.project!;
    final comp = project.newComposition(name: 'Transitions');
    final layer = comp.addSequenceLayer();
    final placed = comp.cutInsertSolid(
        definition: const BridgeSolidDef(
            name: 'Clip',
            width: 320,
            height: 180,
            colour: BridgeColourRgba(r: 1, g: 0, b: 0, a: 1)),
        target: layer.internallayerId,
        startFrame: 20,
        endFrame: 140);
    for (final tail in [false, true]) {
      expect(
          comp.cutSetTransition(
              clip: placed.clip,
              endEdge: tail,
              frames: 12,
              kind: tail ? 'iris_wipe' : 'linear_wipe',
              linked: false),
          BridgeCutResult.done);
    }
    expect(layer.getClips().single.transitionIn, 'linear_wipe');
    expect(layer.getClips().single.transitionOut, 'iris_wipe');
    expect(comp.cutRazor(layers: [layer], atFrame: 80, linked: false),
        BridgeCutResult.done);
    final pair = layer.getClips()
      ..sort((a, b) => a.startFrame.compareTo(b.startFrame));
    expect(pair.first.transitionIn, 'linear_wipe');
    expect(pair.first.transitionOut, isNull);
    expect(pair.last.transitionIn, isNull);
    expect(pair.last.transitionOut, 'iris_wipe');
    expect(layer.getClipTransition(clip: pair.last.id, edge: true), isNotNull);
    for (final kind in ['linear_wipe', 'radial_wipe']) {
      expect(
          comp.cutSetTransition(
              clip: pair.last.id,
              endEdge: false,
              frames: kind == 'linear_wipe' ? 10 : 20,
              kind: kind,
              linked: false),
          BridgeCutResult.done);
      final clips = layer.getClips()
        ..sort((a, b) => a.startFrame.compareTo(b.startFrame));
      expect(clips.first.endFrame - clips.last.startFrame, 10);
      expect(clips.last.transition, kind);
      expect(clips.last.transitionOut, 'iris_wipe');
    }
    expect(
        comp.cutTransition(
            clip: pair.last.id, endEdge: false, frames: 0, linked: false),
        BridgeCutResult.done);
    expect(layer.getClips().where((c) => c.transition != null), isEmpty);
    project.undo();
    expect(layer.getClips().where((c) => c.transition == 'radial_wipe'),
        hasLength(1));
  }, skip: !engineAvailable);
}
