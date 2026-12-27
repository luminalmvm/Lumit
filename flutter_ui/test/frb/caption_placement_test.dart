import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart' show ViewerGizmoLayer;
import 'package:lumit_flutter/panels/viewer_panel_frb.dart' show ViewerPanelFrb;
import 'package:lumit_flutter/state/dock.dart' show WorkspacePreset;
import 'package:lumit_flutter/panels/caption_styles.dart';
import 'package:lumit_flutter/state/caption_tracks.dart';
import 'package:lumit_flutter/state/layer_bounds.dart' show captionGeometry;
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeTextAlign;
import 'package:lumit_flutter/src/rust/api/assets/style.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';

import 'frb_test_support.dart';
import 'test_signal.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async {
    await initEngineForTests();
    initTestSignals();
  });
  tearDownAll(removeTestSignals);

  testWidgets('layer controls follow the visible paragraph without taking clip ownership', (tester) async {
    final session = freshProject();
    final ui = session.uiState, project = session.state.project!;
    final comp = project.newComposition(name: 'Dialogue');
    final media = project.importFootage(path: toneWavFile());
    BridgeRational ms(int ms) => BridgeRational(num: ms, den: 1000);
    const words = ['One', 'two', 'three', 'four'];
    media.setTranscript(
        transcript: BridgeTranscript(
            language: 'en',
            stream: 0,
            model: 'test',
            speakers: const [],
            words: [
          for (final (i, word) in words.indexed)
            BridgeWord(
                text: word,
                start: ms(i * 100),
                end: ms((i + 1) * 100),
                confidence: 1,
                paragraph: i == 0)
        ]));
    expect(
        comp.cutPlace(
            footage: media,
            sourceIn: ms(0),
            sourceOut: ms(500),
            atFrame: 0,
            insert: false,
            linked: true),
        BridgeCutResult.done);
    final captions = comp.createCaptions(
        source: comp.getLayers().single,
        options: BridgeCaptionOptions(
            limits: comp.captionLimitsFor(language: 'en').copyWith(words: 2),
            fillers: true,
            name: 'Captions'),
        look: captionLook(CaptionStyle.plain, height: 1080));
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.model.refresh();
    final clip = captions.captions()!.cues.first.clip!;
    ui.selectTimelineClip(captions, clip);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const ViewerPanelFrb()));
    await tester.pumpAndSettle();
    final viewer = find.byType(ViewerGizmoLayer);
    final child = tester.widget<ViewerGizmoLayer>(viewer).boxes.singleWhere((b) => b.placement != null);
    ui.clearTimelineClips();
    ui.setSelection([captions]);
    await tester.pumpAndSettle();
    final row = tester.widget<ViewerGizmoLayer>(viewer).boxes.singleWhere((b) => b.layer == captions);
    expect(row.isClip, isFalse);
    for (final (i, p) in child.corners.indexed) {
      expect((row.corners[i] - p).distance, lessThan(0.001));
    }
  });

  test('resizing a caption scales the picture once and preserves its own keys', () {
    final project = freshProject().state.project!;
    final comp = project.newComposition(name: 'Dialogue');
    final made = comp.createArtwork(
        artwork: const BridgeArtwork.title(name: 'One two'),
        span: const BridgeArtworkSpan(startFrame: 0, endFrame: 90));
    final layer = made.row;
    layer.enableWordTiming(clip: made.clip!);
    final old = comp.getSettings();
    final keys = BridgeScalar.keyframed([
      for (final frame in [0, 60])
        BridgeKeyframe(
            time: comp.timeOfFrame(frame: frame),
            value: old.width / 2 + frame,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear()),
    ]);
    layer.setTransform(prop: BridgeTransformProp.positionX, value: keys);
    for (final fit in [true, false]) {
      comp.setSettings(scaleContents: fit, settings: BridgeCompSettings(
        name: old.name, width: old.width ~/ 2, height: old.height,
        fpsNum: old.fpsNum, fpsDen: old.fpsDen, duration: old.duration,
        background: old.background, shutterAngle: old.shutterAngle,
        motionBlurSamples: old.motionBlurSamples, motionBlurLimit: old.motionBlurLimit,
      ));
      final row = layer.getTransform();
      final moved = row.positionX as BridgeScalar_Keyframed;
      expect(moved.field0.map((k) => k.value),
          [old.width / 4, old.width / 4 + (fit ? 30 : 60)]);
      expect(row.anchorX, BridgeScalar.static_(old.width / 4));
      final picture = layer.getClips().single.placementTransform!;
      expect(picture.transform.positionX, BridgeScalar.static_(old.width / 4));
      expect((picture.transform.scaleX as BridgeScalar_Static).field0 * picture.factors.$1,
          fit ? 50 : 100);
      project.undo();
      expect(layer.getTransform().positionX, keys);
      expect(comp.getSettings().width, old.width);
    }
  });

  test('manual title timings survive trims, a split, independent edits and undo', () async {
    final project = freshProject().state.project!;
    final comp = project.newComposition(name: 'Titles');
    final made = comp.createArtwork(
        artwork: const BridgeArtwork.title(name: 'One two'),
        span: const BridgeArtworkSpan(startFrame: 5, endFrame: 65));
    final layer = made.row;
    layer.enableWordTiming(clip: made.clip!);
    List<BridgeCue> read() => layer.captions()!.cues;
    final original = read().single;
    expect(original.text, 'One two');
    expect(original.words.first.end, original.words.last.start);
    final placed = layer.getClips().single;
    expect(placed.reachStartFrame, isNull);
    expect(placed.reachEndFrame, isNull);
    final end = comp.durationFrames() + 10;
    expect(
        comp.cutTrim(
            clip: placed.id,
            startFrame: 0,
            endFrame: end,
            linked: false,
            ripple: false,
            overlap: false),
        BridgeCutResult.done);
    final extended = read().single;
    expect(extended.start, comp.timeOfFrame(frame: 0));
    expect(extended.end, comp.timeOfFrame(frame: end));
    expect(extended.words, original.words);
    expect(layer.getClips().single.sourceIn, comp.timeOfFrame(frame: -5));
    final inside = await comp.thumbnail(frame: 10, maxEdge: 480);
    expect(inside, isNotNull);
    expect(inside!.rgba.any((v) => v != 0), isTrue);
    for (final frame in [0, end - 1]) {
      final revealed = await comp.thumbnail(frame: frame, maxEdge: 480);
      expect(revealed?.rgba, orderedEquals(inside.rgba));
    }
    project.undo();
    expect(read().single.words, original.words);
    project.redo();
    expect(read().single.words, original.words);
    project.undo();
    layer.splitCue(cue: 0, atWord: 1);
    expect(read().map((c) => c.text), ['One', 'two']);
    expect(read().last.words.single.start, original.words.last.start);
    layer.setCueText(cue: 1, text: 'three');
    expect(read().map((c) => c.text), ['One', 'three']);
    project.undo();
    project.undo();
    expect(read().single.text, 'One two');
    project.undo();
    expect(layer.captions(), isNull);
    expect(comp.artworkLayer(layer: layer.internallayerId, clip: made.clip!)!.getText()!.text, 'One two');
    project.close();
  });

  test('caption splits keep the same words and animation on both timelines and in Captions', () async {
    final project = freshProject().state.project!;
    final comp = project.newComposition(name: 'Dialogue');
    final made = comp.createArtwork(
        artwork: const BridgeArtwork.title(name: 'One two three four'),
        span: const BridgeArtworkSpan(startFrame: 10, endFrame: 90));
    final layer = made.row;
    layer.enableWordTiming(clip: made.clip!);
    final original = layer.captions()!.cues.single;
    final keys = BridgeScalar.keyframed([
      for (final frame in [10, 60])
        BridgeKeyframe(
            time: comp.timeOfFrame(frame: frame),
            value: frame * 2.0,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear()),
    ]);
    comp.artworkLayer(layer: layer.internallayerId, clip: made.clip!)!
        .setTransform(prop: BridgeTransformProp.positionX, value: keys);
    void checkAnimation(BridgeClip clip) {
      final content = comp.artworkLayer(layer: layer.internallayerId, clip: clip.id)!;
      final position = content.getTransform().positionX as BridgeScalar_Keyframed;
      final origin = clip.startFrame - comp.frameAtTime(time: clip.sourceIn);
      expect(position.field0.map((k) => origin + comp.frameAtTime(time: k.time)), [20, 70]);
    }

    for (final split in <void Function()>[
      () => layer.splitCue(cue: 0, atWord: 2),
      () => layer.splitCueAt(at: comp.timeOfFrame(frame: 43)),
      () => expect(comp.cutRazor(layers: [layer], atFrame: 43, linked: false), BridgeCutResult.done),
      () => comp.splitTimelineLayers(layers: [layer], frame: 43),
    ]) {
      split();
      final clips = layer.getClips();
      final cues = layer.captions()!.cues;
      expect(clips.map((c) => (c.startFrame, c.endFrame)), [(10, 50), (50, 90)]);
      expect(cues.map((c) => c.text), ['One two', 'three four']);
      expect(cues.expand((c) => c.words), original.words);
      for (final (i, clip) in clips.indexed) {
        checkAnimation(clip);
        expect(comp.cutDelete(clips: [clips[1 - i].id], ripple: false, linked: false),
            BridgeCutResult.done);
        layer.trimClip(clip: clip.id, startFrame: 10, endFrame: 90);
        final restored = layer.captions()!.cues.single;
        expect(restored.text, cues[i].text);
        expect(restored.words, cues[i].words);
        checkAnimation(layer.getClips().single);
        project.undo();
        project.undo();
      }
      project.undo();
      expect(layer.captions()!.cues.single.words, original.words);
      project.redo();
      expect(layer.captions()!.cues.map((c) => c.text), ['One two', 'three four']);
      project.undo();
    }
    final video = comp.addSequenceLayer();
    comp.createArtwork(
        artwork: const BridgeArtwork.rectangle(name: 'Shape'),
        span: BridgeArtworkSpan(target: video.internallayerId, startFrame: 10, endFrame: 90));
    expect(comp.cutRazor(layers: [layer, video], atFrame: 43, linked: false), BridgeCutResult.done);
    expect(video.getClips().first.endFrame, 43);
    expect(layer.getClips().first.endFrame, 50);
    layer.splitCue(cue: 1, atWord: 1);
    expect(layer.captions()!.cues.map((c) => c.text), ['One two', 'three', 'four']);
    expect(comp.cutRazor(layers: [layer], atFrame: 58, linked: false), BridgeCutResult.nothing);
    expect(layer.captions()!.cues.expand((c) => c.words), original.words);
    checkAnimation(layer.getClips().last);
    final folder = await Directory.systemTemp.createTemp('lumit-split-');
    addTearDown(() async { await folder.delete(recursive: true); });
    final path = '${folder.path}/Split.lum';
    await project.save(path: path);
    project.close();
    final opened = (await LumitBridgeState.openProject(path: path) as BridgeOpened_Opened).project;
    try {
      final host = CompositionReference(internalproject: opened.internalid, internalid: comp.internalid);
      final saved = host.getLayers().singleWhere((l) => l.internallayerId == layer.internallayerId);
      expect(saved.captions()!.cues.expand((c) => c.words), original.words);
      expect(saved.captions()!.cues.map((c) => c.text), ['One two', 'three', 'four']);
      final last = saved.getClips().last;
      final text = host.artworkLayer(layer: saved.internallayerId, clip: last.id)!;
      expect(text.getTransform().positionX, keys);
    } finally {
      opened.close();
    }
  });

  test('caption grouping follows touching clips through row moves and undo', () {
    final project = freshProject().state.project!;
    final comp = project.newComposition(name: 'Titles');
    final made = comp.createArtwork(
        artwork: const BridgeArtwork.title(name: 'One two three four'),
        span: const BridgeArtworkSpan(startFrame: 0, endFrame: 120));
    final layer = made.row;
    layer.enableWordTiming(clip: made.clip!);
    layer.splitCue(cue: 0, atWord: 3);
    layer.splitCue(cue: 0, atWord: 1);
    final above = comp.addSequenceLayer();
    CaptionTrack read() => CaptionTrack.of(layer.captions()!, comp.fps(), null);
    final middle = read().cues[1].clip!;
    final before = read().boundaries;
    expect(before, hasLength(2));
    void move(bool up) {
      expect(comp.cutMove(
          clips: [middle],
          grabbed: middle,
          target: up ? above : layer,
          byFrames: 0,
          linked: false,
          how: const BridgeCutMove(overlap: false, ripple: false, nudgeTicks: 0)),
          BridgeCutResult.done);
    }

    move(true);
    expect(read().boundaries, isEmpty);
    expect(above.captions()!.cues.single.text, 'two three');
    move(false);
    expect(read().cues.map((c) => c.text), ['One', 'two three', 'four']);
    expect(read().boundaries, before);
    project.undo();
    expect(read().boundaries, isEmpty);
    project.redo();
    expect(read().boundaries, before);
    layer.setCaptionBoundary(first: 0, leftWords: 2);
    expect(read().cues.map((c) => c.text), ['One two', 'three', 'four']);
    project.close();
  });

  test('overlapping voices keep both word ranges and undo as one caption edit', () async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Dialogue');
    final media = project.importFootage(path: toneWavFile());
    BridgeRational ms(int ms) => BridgeRational(num: ms, den: 1000);
    const first = '00000000-0000-4000-8000-000000000001';
    const second = '00000000-0000-4000-8000-000000000002';
    media.setTranscript(transcript: BridgeTranscript(
      language: 'en', stream: 0, model: 'test',
      speakers: const [
        BridgeSpeaker(id: first, name: 'Host'),
        BridgeSpeaker(id: second, name: 'Guest'),
      ],
      words: [
        BridgeWord(text: 'Hello', speaker: first, start: ms(0), end: ms(480), confidence: 1, paragraph: true),
        BridgeWord(text: 'Hi', speaker: second, start: ms(100), end: ms(350), confidence: 1, paragraph: true),
      ],
    ));
    expect(comp.cutPlace(footage: media, sourceIn: ms(0), sourceOut: ms(500),
        atFrame: 0, insert: false, linked: true), BridgeCutResult.done);
    await comp.createScopedCaptions(rows: [], clips: [], region: null,
        options: BridgeCaptionOptions(limits: comp.captionLimitsFor(language: 'en'),
            fillers: true, name: 'Captions'),
        look: captionLook(CaptionStyle.highlight, height: 1080));
    final layers = comp.captionLayers();
    expect(layers, hasLength(2));
    final cues = [for (final layer in layers) layer.captions()!.cues.single];
    expect(cues.map((cue) => cue.text), unorderedEquals(['Hello','Hi']));
    final host = cues.singleWhere((cue) => cue.text=='Hello');
    final guest = cues.singleWhere((cue) => cue.text=='Hi');
    expect(host.words.single.end!.num * guest.words.single.start!.den,
        greaterThan(guest.words.single.start!.num * host.words.single.end!.den));
    project.undo();
    expect(comp.captionLayers(), isEmpty);
    expect(media.transcript()!.words, hasLength(2));
  }, skip: !engineAvailable);

  test('caption titles stay independent after repeating and retranscribing audio',
      () async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Dialogue');
    final media = project.importFootage(path: toneWavFile());
    BridgeRational ms(int ms) => BridgeRational(num: ms, den: 1000);
    media.setTranscript(
        transcript: BridgeTranscript(
      language: 'en',
      stream: 0,
      model: 'test',
      speakers: const [],
      words: [
        BridgeWord(
            text: 'Hello',
            start: ms(0),
            end: ms(250),
            confidence: .04,
            paragraph: true)
      ],
    ));
    final limit = comp.captionLimitsFor(language: 'en');
    expect(
        comp.cutPlace(
            footage: media,
            sourceIn: ms(0),
            sourceOut: ms(500),
            atFrame: 0,
            insert: false,
            linked: true),
        BridgeCutResult.done);
    final audio = comp.getLayers().single;
    final options =
        BridgeCaptionOptions(limits: limit, fillers: true, name: 'Captions');
    final look = captionLook(CaptionStyle.highlight, height: 1080);
    final captions = await comp.createScopedCaptions(
        rows: [], clips: [], region: null, options: options, look: look);
    expect(
        comp.cutPlace(
            target: audio,
            footage: media,
            sourceIn: ms(0),
            sourceOut: ms(500),
            atFrame: 120,
            insert: false,
            linked: true),
        BridgeCutResult.done);
    List<String> words() =>
        captions.captions()!.cues.map((cue) => cue.text).toList();
    expect(words(), ['Hello']);
    final original = captions.captions()!.cues.single;
    expect(captions.getClips().single.id, original.clip);
    final title = comp.artworkLayer(layer: captions.internallayerId, clip: original.clip!)!;
    expect(title.getText()!.text, 'Hello');
    final id = original.clip!;
    expect(
        comp.cutMove(
            clips: [id],
            grabbed: id,
            byFrames: 15,
            linked: true,
            how: const BridgeCutMove(overlap: false, ripple: false, nudgeTicks: 0)),
        BridgeCutResult.done);
    final moved = captions.captions()!.cues.single;
    final delta = 15 / comp.fps();
    double seconds(BridgeRational t) => t.num / t.den;
    expect(seconds(moved.words.single.start!), closeTo(delta, 1e-8));
    expect(seconds(moved.start!), closeTo(delta, 1e-8));
    project.undo();
    expect(captions.captions()!.cues.single.words.single.start, original.words.single.start);

    captions.timeCueWord(index: 0, word: 0, start: ms(20), end: original.words.single.end!);
    expect(media.transcript()!.words.single.start.num, 0);
    final start = captions.captions()!.cues.single.words.single.start!;
    expect(start.num / start.den, closeTo(.02, 1e-8));
    project.undo();
    final beforeText = comp.readTimeline();
    title.setText(document: title.getText()!.copyWith(text: 'Hello there'));
    final updated = comp.readTimeline(since: beforeText.revision);
    expect(updated.model.layers.expand((l) => l.info.clips)
        .singleWhere((clip) => clip.id == id).sourceName, 'Hello there');
    expect(words(), ['Hello there']);
    project.undo();
    expect(words(), ['Hello']);
    captions.setCueText(cue: 0, text: 'First, take!');
    expect(title.getText()!.text, 'First, take!');
    final replacement = captions.captions()!.cues.single.words;
    expect(replacement.first.start, original.words.single.start);
    expect(replacement.first.end, replacement.last.start);
    expect(replacement.last.end, original.words.single.end);
    captions.setCueText(cue: 0, text: 'First,✨ take!');
    final attached = captions.captions()!.cues.single.words;
    expect(attached.map((w) => (w.start, w.end)),
        replacement.map((w) => (w.start, w.end)));
    expect(attached.first.text, 'First,✨');
    captions.setCueText(cue: 0, text: 'First, ✨ take!');
    final emoji = captions.captions()!.cues.single.words;
    expect(emoji.map((w) => w.text), ['First,', '✨', 'take!']);
    expect(emoji[1].start, emoji.first.end);
    expect(emoji[1].end, emoji.last.start);
    expect(emoji.last.start, replacement.last.start);
    expect(emoji[1].start, isNot(emoji[1].end));
    expect(title.getText()!.text, 'First, ✨ take!');
    project.undo();
    project.undo();
    final scoped = await comp.createScopedCaptions(
        rows: [audio.internallayerId],
        clips: [],
        region: (comp.timeOfFrame(frame: 120), comp.timeOfFrame(frame: 149)),
        options: options,
        look: look);
    expect(scoped.captions()!.cues.single.text, 'Hello');
    media.setTranscript(
        transcript: BridgeTranscript(
      language: 'en',
      stream: 0,
      model: 'test',
      speakers: const [],
      words: [
        BridgeWord(
            text: 'Good,',
            start: ms(0),
            end: ms(115),
            confidence: 1,
            paragraph: true),
        BridgeWord(
            text: 'morning!',
            start: ms(115),
            end: ms(250),
            confidence: 1,
            paragraph: false),
      ],
    ));
    expect(words(), ['First, take!']);
    final before = captions.captions()!;
    captions.setCaptionLimits(
        limits: before.limits.copyWith(removePunctuation: 2), rebuild: false);
    expect(words(), ['First take!']);
    expect(scoped.captions()!.cues.single.text, 'Hello');
    expect(media.transcript()!.words.first.text, 'Good,');
    expect(captions.captions()!.cues.last.words.first.end,
        before.cues.last.words.first.end);
    project.undo();
    expect(words(), ['First, take!']);
    project.undo();
    expect(words(), ['First, take!']);
    final file = File(toneWavFile().replaceFirst(RegExp(r'\.wav$'), '.srt'));
    await captions.exportCaptions(
        format: BridgeCaptionFormat.srt, path: file.path);
    expect(file.readAsStringSync(), contains('First'));
    expect(file.readAsStringSync(), isNot(contains('Hello')));
    project.undo();
    project.undo();
    expect(words(), ['Hello']);
    project.redo();
    expect(words(), ['First, take!']);
    final firstUse = audio.getClips().first.id;
    expect(
        comp.cutMoveToNewSoundLayer(
            clip: firstUse,
            byFrames: 0,
            linked: true,
            how: const BridgeCutMove(
                overlap: false, ripple: false, nudgeTicks: 0)),
        BridgeCutResult.done);
    expect(words(), ['First, take!']);
    final savedPath = file.path.replaceFirst(RegExp(r'\.srt$'), '.lum');
    await project.save(path: savedPath);
    project.close();
    final result = await LumitBridgeState.openProject(path: savedPath);
    expect(result, isA<BridgeOpened_Opened>());
    final reopened = (result as BridgeOpened_Opened).project;
    Iterable<ItemReference> items(List<ItemReference> entries) sync* {
      for (final entry in entries) {
        yield entry;
        if (entry case ItemReference_Folder(:final field0)) {
          yield* items(field0.getChildren());
        }
      }
    }

    final restored = items(reopened.getItems())
        .whereType<ItemReference_Composition>()
        .single
        .field0;
    final restoredCaption =
        restored.getLayers().firstWhere((layer) => layer.captions() != null);
    expect(restoredCaption.captions()!.cues.map((cue) => cue.text),
        ['First, take!']);
    reopened.close();
  });
  test('moving an edge word changes the grouping but keeps measured timing',
      () async {
    final project = freshProject().state.project!;
    final comp = project.newComposition(name: 'Dialogue');
    final media = project.importFootage(path: toneWavFile());
    BridgeRational ms(int ms) => BridgeRational(num: ms, den: 1000);
    const words = ['One', 'two', 'three', 'four'];
    media.setTranscript(
        transcript: BridgeTranscript(
            language: 'en',
            stream: 0,
            model: 'test',
            speakers: const [],
            words: [
          for (final (i, word) in words.indexed)
            BridgeWord(
                text: word,
                start: ms(i * 100),
                end: ms((i + 1) * 100),
                confidence: 1,
                paragraph: i == 0)
        ]));
    expect(
        comp.cutPlace(
            footage: media,
            sourceIn: ms(0),
            sourceOut: ms(500),
            atFrame: 0,
            insert: false,
            linked: true),
        BridgeCutResult.done);
    final captions = comp.createCaptions(
        source: comp.getLayers().single,
        options: BridgeCaptionOptions(
            limits: comp.captionLimitsFor(language: 'en').copyWith(words: 2),
            fillers: true,
            name: 'Captions'),
        look: captionLook(CaptionStyle.plain, height: 1080));
    List<BridgeCue> read() => captions.captions()!.cues;
    expect(read().map((cue) => cue.text), ['One two', 'three four']);
    final original = read().first;
    final speech = read().expand((cue) => cue.words.map((w) => (w.start, w.end))).toList();
    final style = captions.getText()!;
    final rect = captionGeometry(style, original.text)!.paragraph!;
    final title = comp.artworkLayer(layer: captions.internallayerId, clip: original.clip!)!;
    final other = comp.artworkLayer(layer: captions.internallayerId, clip: read().last.clip!)!;
    expect(captions.getInfo().textSource!.size, style.size);
    title.setText(document: title.getText()!.copyWith(size: style.size + 10));
    final changedStyle = style.copyWith(
      size: style.size + 20,
      style: style.style.copyWith(emojiFamily: 'Apple Color Emoji'),
      paragraph: style.paragraph.copyWith(align: BridgeTextAlign.right),
    );
    captions.setText(document: changedStyle);
    expect(title.getText()!.size, style.size + 10);
    expect(other.getText()!.size, style.size + 20);
    expect(title.getText()!.style.emojiFamily, 'Apple Color Emoji');
    expect(title.getText()!.paragraph.align, BridgeTextAlign.right);
    expect(captions.getInfo().textSource!.size, style.size + 20);
    captions.resetCaptionStyle(clip: original.clip!);
    expect(title.getText()!.size, style.size + 20);
    project.undo();
    expect(title.getText()!.size, style.size + 10);
    captions.applyCaptionStyle(document: title.getText()!);
    expect(other.getText()!.size, style.size + 10);
    expect(other.getText()!.text, 'three four');
    expect(read().expand((cue) => cue.words.map((w) => (w.start, w.end))), speech);
    project.undo();
    project.undo();
    expect(other.getText()!.size, style.size);
    expect(title.getText()!.size, style.size + 10);
    project.undo();
    final pivot = title.getInfo().transform;
    expect((pivot.anchorX as BridgeScalar_Static).field0, closeTo(rect.center.dx, 0.001));
    expect((pivot.anchorY as BridgeScalar_Static).field0, closeTo(rect.center.dy, 0.001));
    captions.setText(document: style.copyWith(paragraph: style.paragraph.copyWith(
        align: BridgeTextAlign.left, vertical: BridgeVerticalAlign.middle)));
    final shifted = title.getInfo().transform;
    for (final c in read()) {
      final item = comp.artworkLayer(layer: captions.internallayerId, clip: c.clip!)!;
      expect(item.getText()!.paragraph.align, BridgeTextAlign.left);
      expect(item.getText()!.text, c.text);
    }
    expect(shifted.anchorX, pivot.anchorX);
    expect(shifted.anchorY, pivot.anchorY);
    expect(captionGeometry(captions.getText(), 'a different caption')!.paragraph, rect);
    project.undo();
    captions.setCaptionLimits(
        limits: captions.captions()!.limits.copyWith(charsPerLine: 10, lines: 1), rebuild: false);
    captions.moveCaptionWord(cue: 0, previous: false);
    expect(read().last.text, 'two three four');
    project.undo();
    captions.setCaptionBoundary(first: 0, leftWords: 3);
    expect(read().first.text, 'One two three');
    project.undo();
    captions.mergeCues(first: 0, count: 2);
    expect(read().single.text, 'One two three four');
    project.undo();
    project.undo();
    captions.timeWordBoundary(index: 0, word: 1, at: ms(286));
    final short = CaptionTrack.of(captions.captions()!, 60, null);
    expect(short.speech.length, 4);
    expect(short.speechAt(17.5), 2);
    expect(short.sharedEdge(2), isTrue);
    expect(short.boundaries.single.at, 0);
    expect(short.starts.last, 12);
    project.undo();
    for (final edge in [150, 250]) {
      captions.timeWordBoundary(index: 0, word: 1, at: ms(edge));
      final timed = media.transcript()!.words;
      expect(timed[1].end, timed[2].start);
      expect(timed[1].end.num / timed[1].end.den, closeTo(.2, 1e-6));
      final placed = read().first.words.last.end!;
      expect(placed.num / placed.den, closeTo(edge / 1000, 1e-6));
      expect(read().first.words.last.end, read().last.words.first.start);
      expect(read().map((cue) => cue.text), ['One two', 'three four']);
      project.undo();
      expect(read().expand((cue) => cue.words.map((w) => (w.start, w.end))), speech);
    }
    captions.timeWordBoundary(index: 0, word: 0, at: ms(50));
    project.undo();
    project.redo();
    final firstEnd = read().first.words.first.end!;
    expect(firstEnd.num / firstEnd.den, closeTo(.05, 1e-6));
    expect(read().first.words[1].start, firstEnd);
    project.undo();
    for (final k in [0, 4]) {
      captions.setCaptionBoundary(first: 0, leftWords: k);
      expect(read().single.words.map((w) => (w.start, w.end)), speech);
      project.undo();
    }
    captions.setCueSpan(cue: 0, start: ms(100), end: original.end!);
    final track = CaptionTrack.of(captions.captions()!, comp.fps(), null);
    expect(track.speech.length, 4);
    expect(track.speech.first.start, 0);
    expect(track.starts.first, greaterThan(0));
    expect(track.speechAt(0), 0);
    expect(track.at(0), isNull);
    expect(track.boundaries.single.at, 0);
    final trimmedStart = read().first.start;
    captions.setCueText(cue: 0, text: 'ONE two');
    expect(media.transcript()!.words.first.text, 'One');
    expect(read().first.text, 'ONE two');
    expect(read().first.start, trimmedStart);
    project.undo();
    expect(media.transcript()!.words.first.text, 'One');
    expect(read().first.text, original.text);
    expect(read().expand((cue) => cue.words.map((w) => (w.start, w.end))), speech);
    captions.resetCueEdge(cue: 0, end: false);
    expect(read().first.start, original.start);
    project.undo();
    expect(read().first.start!.num, greaterThan(0));
    project.undo();
    captions.setCaptionBoundary(first: 0, leftWords: 3);
    expect(read().map((cue) => cue.text), ['One two three', 'four']);
    expect(read().expand((cue) => cue.words.map((w) => (w.start, w.end))), speech);
    project.undo();
    expect(read().map((cue) => cue.text), ['One two', 'three four']);
    final last = read().last;
    captions.setCueSpan(cue: 1, start: ms(300), end: last.end!);
    expect(read().last.end, last.end, reason: 'Trimming in must leave the exit alone');
    project.undo();
    final start = original.start!;
    final end = original.end!;
    for (final edge in [start, end]) {
      final frames = edge.num * comp.fps() / edge.den;
      expect(frames, closeTo(frames.round(), 0.000001));
    }
    captions.timeCueWord(index: 0, word: 0, start: ms(10), end: ms(80));
    final changed = read().first.words.first;
    final source = media.transcript()!.words.first;
    expect(source.start.num / source.start.den, closeTo(0, 1e-8));
    expect(source.end.num / source.end.den, closeTo(0.1, 1e-8));
    expect(changed.start!.num / changed.start!.den, closeTo(0.01, 0.000001));
    expect(changed.end!.num / changed.end!.den, closeTo(0.08, 0.000001));
    project.undo();
    expect(read().first.words.first.start, original.words.first.start);
    expect(media.transcript()!.words.first.start.num, 0);
    final measured = read()
        .expand((cue) => cue.words.map((word) => (word.start, word.end)))
        .toList();
    expect(captions.moveCaptionWord(cue: 0, previous: false), 1);
    expect(read().map((cue) => cue.text), ['One', 'two three four']);
    expect(
        read().expand((cue) => cue.words.map((word) => (word.start, word.end))),
        measured);
    captions.timeCueWord(index: 1, word: 0, start: ms(110), end: ms(180));
    captions.timeCueWord(index: 1, word: 0, start: ms(125), end: ms(175));
    expect(read().map((cue) => cue.text), ['One', 'two three four']);
    final splitWord = read()[1].words.first;
    expect(splitWord.start!.num / splitWord.start!.den, closeTo(0.125, 1e-8));
    expect(splitWord.end!.num / splitWord.end!.den, closeTo(0.175, 1e-8));
    project.undo();
    project.undo();
    expect(read().map((cue) => cue.text), ['One', 'two three four']);
    project.undo();
    expect(read().map((cue) => cue.text), ['One two', 'three four']);
  });
}
