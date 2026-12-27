import 'dart:io';
import 'dart:ui' show PictureRecorder, ImageByteFormat;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/audio_timeline_clips_frb.dart' show audioClipGainY;
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart' show cutClipBox;
import 'package:lumit_flutter/panels/panels_frb.dart' show buildPanelBodyFrb;
import 'package:lumit_flutter/panels/cut_timeline_lane.dart' show CutTrackPainter;
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_lane_bottom_bar_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart'
    show TimelineRuler;
import 'package:lumit_flutter/panels/timeline_panel_frb.dart'
    show TimelinePanelFrb;
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/state/dock.dart' show Panel, PanelPane, WorkspacePreset;
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/state/comp_time.dart' show writeMarkers;
import 'package:uuid/uuid.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/widgets/controls.dart'
    show closeLumitPopups, lumitPopupOpen;

import 'package:lumit_flutter/theme/theme.dart' show AnimationLevel;


import 'frb_test_support.dart';
import 'package:lumit_flutter/panels/graph_channels.dart' show graphChannels;
import 'package:lumit_flutter/panels/graph_edits.dart' show commitChannelEdits;
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show retimePath;
import 'test_signal.dart';

/// Counts widget rebuilds by name, from the framework's own log - the rebuild
/// budget file's own counter, kept here so this panel's gates do not depend on
/// the Timeline's fixture.
class _Rebuilds {
  final Map<String, int> byName = {};
  bool counting = false;
  DebugPrintCallback? _previous;

  void install() {
    _previous = debugPrint;
    debugPrint = (String? message, {int? wrapWidth}) {
      if (!counting || message == null) return;
      var line = message;
      final tail = line.lastIndexOf('): ');
      if (tail >= 0) line = line.substring(tail + 3);
      line = line.replaceFirst(RegExp(r'^(Building|Rebuilding)\s+'), '');
      final name = line.trim().split(RegExp(r'[\s(<{-]')).first;
      byName[name] = (byName[name] ?? 0) + 1;
    };
    debugPrintRebuildDirtyWidgets = true;
  }

  /// Both globals back where they were - `flutter_test` fails the test if a
  /// foundation debug variable is left set.
  void remove() {
    debugPrintRebuildDirtyWidgets = false;
    if (_previous != null) debugPrint = _previous!;
  }

  int get total => byName.values.fold(0, (a, b) => a + b);
  void reset() => byName.clear();

  String ranking() {
    final entries = byName.entries.toList()
      ..sort((a, b) => b.value.compareTo(a.value));
    return entries.take(15).map((e) => '${e.value}x ${e.key}').join('\n');
  }
}

/// Counts what crosses the bridge, by name. The budget file's own shape, kept
/// here so this panel's gate does not depend on the Timeline's fixture.
class _Calls extends BaseHandler {
  final Map<String, int> byName = {};
  bool counting = false;

  /// The calls that put a clip somewhere else. A drag is allowed one of these,
  /// on release (docs/impl/audio-timeline.md §6, plan 11).
  static const _writes = {
    'composition_reference_cut_move',
    'composition_reference_cut_move_to_new_sound_layer',
    'composition_reference_cut_trim',
    'composition_reference_edit_selection',
    'layer_reference_slide_clip',
    'layer_reference_move_clip',
    'layer_reference_trim_clip',
  };

  int get writes => _writes.fold(0, (sum, name) => sum + (byName[name] ?? 0));

  void reset() => byName.clear();

  String ranking() {
    final entries = byName.entries.toList()
      ..sort((a, b) => b.value.compareTo(a.value));
    return entries.take(10).map((e) => '${e.value}x ${e.key}').join('\n');
  }

  bool _armed = false;

  void _tick(String name) {
    if (name.endsWith('stage_arm')) _armed = true;
    final key = _armed && !name.contains('_stage_') ? 'staged:$name' : name;
    if (name.endsWith('stage_disarm')) _armed = false;
    if (counting) byName[key] = (byName[key] ?? 0) + 1;
  }

  @override
  Future<S> executeNormal<S, E extends Object>(NormalTask<S, E> task) {
    _tick(task.constMeta.debugName);
    return super.executeNormal(task);
  }

  @override
  S executeSync<S, E extends Object, WireSyncType>(
      SyncTask<S, E, WireSyncType> task) {
    _tick(task.constMeta.debugName);
    return super.executeSync(task);
  }
}

void main() {
  final calls = _Calls();
  final audioPanel = Builder(
    builder: (context) => buildPanelBodyFrb(context, Panel.audioTimeline.pane()),
  );

  Finder laneOf(LayerReference layer) =>
      find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));

  CutTrackPainter painterOf(WidgetTester tester, LayerReference layer) =>
      tester.widget<CustomPaint>(laneOf(layer)).painter! as CutTrackPainter;

  Rect clipBox(WidgetTester tester, LayerReference layer, BridgeClip clip) {
    final lane = tester.getRect(laneOf(layer));
    final axis = painterOf(tester, layer).axis;
    final (x, width) = cutClipBox(axis, clip.startFrame, clip.endFrame);
    return Rect.fromLTWH(lane.left + x, lane.top, width, lane.height);
  }

  void focusAudio(LumitUiState ui) {
    ui.workspace.applyWorkspacePreset(WorkspacePreset.audio);
    ui.activePane.value = Panel.audioTimeline.pane();
  }

  setUpAll(() => initEngineForTests(handler: calls));
  setUpAll(initTestSignals);
  tearDownAll(removeTestSignals);

  /// A comp with one of each kind of track: a music layer, which is a track
  /// with a lane of its own, and the sound from a placed composition.
  Future<({LumitState state, LumitUiState ui, CompositionReference comp, String music, String nested, String picture})>
      mount(WidgetTester tester) async {
    final p = freshProject();
    final wav = p.state.project!.importFootage(path: toneWavFile());
    final inner = p.state.project!.newComposition(name: 'Music');
    inner.addFootageLayer(footage: wav);
    final scene = p.state.project!.newComposition(name: 'Scene');
    scene.addFootageLayer(footage: wav);
    final music = scene.getLayers().single.internallayerId.toString();
    final picture = scene.addPrecompLayer(comp: inner);
    final nested = scene.getLayers().singleWhere((layer) =>
        layer != picture && layer.internallayerId.toString() != music);
    p.uiState.setSelectedComp(scene);
    p.uiState.model.refresh();

    focusAudio(p.uiState);
    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: audioPanel,
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 600),
    ));
    await tester.pump();
    // The audio and picture probes are real trips into FFmpeg.
    await settleFrb(tester, minRounds: 8);
    return (state:p.state, ui: p.uiState, comp: scene, music: music,
        nested: nested.internallayerId.toString(),
        picture: picture.internallayerId.toString());
  }

  testWidgets('lists the audio tracks of a placement separately from picture',
      (tester) async {
    final p = await mount(tester);

    for (final id in [p.music, p.nested]) {
      final layer = p.comp.getLayers()
          .firstWhere((layer) => layer.internallayerId.toString() == id);
      expect(find.byKey(ValueKey('ctl-row-$id')), findsOneWidget);
      expect(painterOf(tester, layer).track.clips.single.id, layer.getClips().single.id);
    }
    expect(find.byKey(ValueKey('ctl-row-${p.picture}')), findsNothing);
  });

  testWidgets('viewing and muting in Audio never adds a Sound mix edit',
      (tester) async {
    final p = await mount(tester);
    final music = p.comp.getLayers().firstWhere(
        (layer) => layer.internallayerId.toString() == p.music);
    final before = music.getInfo().switches.audible;
    calls
      ..reset()
      ..counting = true;
    await tester.tap(find.byKey(ValueKey('ctl-audible-${p.music}')));
    await settleFrb(tester, minRounds: 3);
    calls.counting = false;
    expect(music.getInfo().switches.audible, !before);
    expect(p.comp.soundMix(), isFalse);
    expect(calls.byName['composition_reference_set_sound_mix'] ?? 0, 0);
  });

  testWidgets('a press on a track picks its layer and lights the name',
      (tester) async {
    final p = await mount(tester);
    final name = find.byKey(ValueKey<String>('ctl-name-${p.music}'));
    final resting = tester.widget<Text>(name).style;

    await tester.tap(name);
    await tester.pump();
    expect(p.ui.selectedLayer.value?.internallayerId.toString(), p.music,
        reason: 'the press is the shell selection, so the Effect controls '
            'panel follows the track');
    expect(tester.widget<Text>(name).style, isNot(resting),
        reason: "a picked track's name reads at full strength");

    await tester.tap(find.byKey(ValueKey<String>('ctl-name-${p.nested}')));
    await tester.pump();
    expect(p.ui.selectedLayer.value?.internallayerId.toString(), p.nested);

    final music = p.comp.getLayers().firstWhere(
        (layer) => layer.internallayerId.toString() == p.music);
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 3);
    final clip = music.getClips().single;
    p.ui.selectTimelineClip(music, clip.id);
    await tester.tap(find.byKey(ValueKey<String>('ctl-audible-${p.music}')));
    await tester.pump();
    expect(p.ui.cutClip.value?.clip, clip.id);
  });

  /// A **short** comp with two audio tracks, one above the other.
  ///
  /// One second at the default rate, so half a second of tone covers half the
  /// lanes and a clip is wide enough to take hold of, read the header of, and
  /// drag on to the row below.
  ///
  /// [beside] mounts a second panel under this one, for the claims: the shell's
  /// key slots hold one callback each, and the point of the arbitration is that
  /// two panels can stand on screen without taking them from each other.
  Future<
          ({
            LumitUiState ui,
            LayerReference top,
            LayerReference bottom,
            FootageReference wav
          })>
      mountClips(WidgetTester tester,
          {Widget? beside,
          Size size = const Size(1280, 600),
          BridgeRational duration =
              const BridgeRational(num: 1, den: 1)}) async {
    final p = freshProject();
    final wav = p.state.project!.importFootage(path: toneWavFile());
    final defaults = BridgeCompSettings.defaults();
    final scene = p.state.project!.newComposition(
      name: 'Scene',
      settings: BridgeCompSettings(
        name: 'Scene',
        width: defaults.width,
        height: defaults.height,
        fpsNum: defaults.fpsNum,
        fpsDen: defaults.fpsDen,
        duration: duration,
        background: defaults.background,
        shutterAngle: defaults.shutterAngle,
        motionBlurSamples: defaults.motionBlurSamples,
        motionBlurLimit: defaults.motionBlurLimit,
      ),
    );
    scene.addFootageLayer(footage: wav);
    scene.addFootageLayer(footage: wav);
    final layers = scene.getLayers();
    p.uiState.setSelectedComp(scene);
    p.uiState.model.refresh();

    focusAudio(p.uiState);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: beside == null
          ? audioPanel
          : Column(children: [
              Expanded(child: audioPanel),
              Expanded(child: beside),
            ]),
      state: p.state,
      uiState: p.uiState,
      size: size,
    ));
    await tester.pump();
    await settleFrb(tester, minRounds: 8);
    return (ui: p.uiState, top: layers.first, bottom: layers.last, wav: wav);
  }

  test('silence cuts follow the preview across included layers and undo together', () async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Dialogue');
    final file = File(toneWavFile());
    final samples = file.readAsBytesSync();
    samples.fillRange(44 + 1600, 44 + 6400, 0);
    file.writeAsBytesSync(samples);
    final voice = project.importFootage(path: file.path);
    final music = project.importFootage(path: toneWavFile());
    comp.addFootageLayer(footage: music);
    comp.addFootageLayer(footage: voice);
    final tracks = comp.getLayers();
    final dialogue = tracks.first;
    final original = dialogue.getClips().single;
    final other = tracks.last.getClips().single;
    tracks.last.setVolumeDb(value: BridgeScalar.keyframed([
      for (final frame in [0, original.endFrame])
        BridgeKeyframe(time: comp.timeOfFrame(frame: frame), value: -6,
            interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear()),
    ]));
    int lastKey(LayerReference row) => comp.frameAtTime(
        time: (row.getVolumeDb() as BridgeScalar_Keyframed).field0.last.time);
    final excluded = tracks.last.duplicate();
    excluded.setSwitch(switch_: BridgeLayerSwitch.excludeFromRipple, on_: true);
    final protected = excluded.getClips().single;
    final scan = await comp.scanSilence(clips: [original.id]);
    expect(await scan.advance(), 1);
    expect(await scan.preview(thresholdDb: -40, minimum: original.endFrame,
        before: 0, after: 0), isEmpty);
    final cut = (await scan.preview(thresholdDb: -40, minimum: 2,
        before: 1, after: 1)).single;
    expect(dialogue.getClips().single.id, original.id);
    expect(await scan.apply(), BridgeCutResult.done);
    final pieces = dialogue.getClips();
    expect(pieces, hasLength(2));
    expect(pieces.first.endFrame, cut.startFrame);
    expect(pieces.last.startFrame, cut.startFrame);
    expect(pieces.last.endFrame, original.endFrame - cut.endFrame + cut.startFrame);
    final musicPieces = tracks.last.getClips();
    expect(musicPieces, hasLength(2));
    expect(musicPieces.last.startFrame, cut.startFrame);
    expect(musicPieces.last.endFrame, pieces.last.endFrame);
    expect(lastKey(tracks.last), pieces.last.endFrame);
    expect(lastKey(excluded), original.endFrame);
    expect(excluded.getClips().single.id, protected.id);
    expect(excluded.getClips().single.endFrame, protected.endFrame);
    expect(await scan.apply(), BridgeCutResult.stale);
    project.undo();
    expect(tracks.last.getClips().single.id, other.id);
    expect(lastKey(tracks.last), original.endFrame);
    expect(dialogue.getClips().single.id, original.id);
    expect(dialogue.getClips().single.endFrame, original.endFrame);
  });

  testWidgets('a source and its marks stay beside the programme across workspaces', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final clip = project.importFootage(path: toneWavFile());
    final programme = project.newComposition(name: 'Programme');
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    ui.setSelectedComp(programme);
    ui.openFootageView(clip);
    final source = ui.sourceView!;
    source.sourceFrame = 2;
    ui.markSource(source, markIn: true);
    source.sourceFrame = 6;
    ui.markSource(source, markIn: false);
    final history = project.historyEntries().length;
    for (final page in [WorkspacePreset.cut, WorkspacePreset.nodes, WorkspacePreset.audio, WorkspacePreset.edit]) {
      ui.workspace.applyWorkspacePreset(page);
      expect(ui.sourceView?.itemId, clip.internalid.toString());
      expect((ui.sourceView?.sourceIn, ui.sourceView?.sourceOut, ui.sourceView?.sourceFrame), (2, 6, 6));
      expect(ui.selectedComp, programme);
    }
    expect(project.historyEntries().length, history);
  });

  testWidgets('an Audio razor cuts sound without splitting hidden picture', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final audio = project.importFootage(path: toneWavFile());
    final angles = project.newComposition(name: 'Angles');
    angles.createArtwork(
      artwork: const BridgeArtwork.rectangle(name: 'Frame'),
      span: const BridgeArtworkSpan(startFrame: 0, endFrame: 20),
    );
    angles.addFootageLayer(footage: audio);
    angles.setMulticam(on_: true);
    final scene = project.newComposition(name: 'Programme');
    expect(scene.cutPlaceComp(comp: angles, atFrame: 0), BridgeCutResult.done);
    final rows = scene.getLayers();
    final sound = rows.firstWhere((r) => r.getKind() == BridgeLayerKind.audio);
    final picture = rows.firstWhere((r) => r.getKind() == BridgeLayerKind.sequence);
    final start = sound.getClips().single;
    expect(start.link, isNotNull);
    expect(start.link, picture.getClips().single.link);
    focusAudio(ui);
    ui.setSelectedComp(scene);
    ui.model.refresh();
    final image = picture.getClips().single.id;
    final both = {image.toString(), start.id.toString()};
    ui.selectTimelineClips(both, primary: image.toString());
    ui.openTimelineSource(scene, picture, image, angles);
    ui.returnToTimeline(scene);
    expect(ui.timelineClipIds.value, both);
    expect(ui.carryTiming([image]), isTrue);
    ui.clearTimelineClips();
    await tester.pumpWidget(hostPanel(child: audioPanel,
        state: session.state, uiState: ui));
    await settleFrb(tester, minRounds: 3);
    await tester.tapAt(clipBox(tester, sound, start).center);
    await settleFrb(tester);
    expect(ui.cutClip.value?.clip, start.id);
    Object timing(BridgeClip c) => (c.id, c.link, c.componentLink, c.source, c.sourceIn,
        c.sourceOut, c.startFrame, c.endFrame, c.retime, c.retimed);
    final original = timing(picture.getClips().single);
    final body = clipBox(tester, sound, start).center;
    final region = await tester.startGesture(body,
        kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await region.moveBy(const Offset(-35, 0));
    await region.up();
    await tester.pumpAndSettle();
    final selected = ui.activeCutTimeSelection!;
    expect(timing(sound.getClips().single), timing(start));
    expect(ui.cutClaim!(), isTrue);
    await settleFrb(tester);
    expect(timing(picture.getClips().single), original);
    expect(sound.getClips().last.endFrame, start.endFrame - (selected.end - selected.start));
    project.undo();
    ui.model.refresh();
    await settleFrb(tester);
    expect(timing(sound.getClips().single), timing(start));
    await tester.tapAt(body);
    await settleFrb(tester);
    Future<void> ramp({bool blocked = false}) async {
      final path = retimePath('c:${start.id}');
      final channel = graphChannels(layers: ui.model.layers, selected: [path],
          scope: ui.propertyScope).single;
      final keys = channel.keys;
      final other = blocked ? picture : sound;
      final pan = graphChannels(layers: ui.model.layers, scope: ui.propertyScope,
          selected: ['${other.internallayerId}/audio/pan']).single;
      final rev = scene.documentRevision();
      final applied = commitChannelEdits({
        pan: const BridgeScalar.static_(.25),
        channel: BridgeScalar.keyframed([
        keys.first,
        BridgeKeyframe(time: keys.last.time, value: keys.last.value * .5,
            interpIn: keys.last.interpIn, interpOut: keys.last.interpOut),
      ])});
      await settleFrb(tester);
      expect(applied, !blocked);
      expect(scene.documentRevision(), rev + (blocked ? 0 : 1));
      expect(sound.getClips().single.retimed, !blocked);
      expect(other.getInfo().pan, BridgeScalar.static_(blocked ? 0 : .25));
    }
    picture.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
    ui.model.refresh();
    await ramp(blocked: true);
    expect(timing(sound.getClips().single), timing(start));
    project.undo();
    ui.model.refresh();
    await ramp();
    expect(timing(picture.getClips().single), original);
    project.undo();
    ui.model.refresh();
    ui.audioLinked.value = true;
    ui.activePane.value = Panel.retime.pane();
    await ramp();
    expect(picture.getClips().single.retime, sound.getClips().single.retime);
    project.undo();
    ui.model.refresh();
    ui.activePane.value = Panel.audioTimeline.pane();
    await settleFrb(tester);
    await tester.pump(const Duration(milliseconds: 500));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await tester.tapAt(clipBox(tester, sound, start).center);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    await settleFrb(tester);
    await ramp();
    expect(timing(picture.getClips().single), original);
    project.undo();
    ui.model.refresh();
    expect(timing(picture.getClips().single), original);
    expect(timing(sound.getClips().single), timing(start));
    ui.audioLinked.value = false;
    await settleFrb(tester);
    Future<void> cut(int frame) async {
      final item = sound.getClips().first;
      final box = clipBox(tester, sound, item);
      final where = Offset(box.left + box.width * frame / (item.endFrame - item.startFrame), box.bottom - 6);
      ui.tools.select(ToolMode.razor);
      await tester.pump();
      await tester.tapAt(where);
      await settleFrb(tester, minRounds: 3);
    }
    await cut(start.endFrame ~/ 2);
    expect(sound.getClips(), hasLength(2));
    expect(picture.getClips(), hasLength(1));
    expect(ui.cutLinked.value, isTrue);
    ui.audioLinked.value = true;
    await cut(sound.getClips().first.endFrame ~/ 2);
    expect(sound.getClips(), hasLength(3));
    expect(picture.getClips(), hasLength(2));
  });

  testWidgets('scrolling draws the newly visible part of a source waveform',
      (tester) async {
    final session = await mountClips(tester);
    final id = session.top.getClips().single.id.toString();
    CutTrackPainter picture() => painterOf(tester, session.top);
    final bar = tester.widget<LaneBottomBar>(find.byType(LaneBottomBar));
    bar.onZoomLive(32);
    await tester.pump();
    await settleFrb(tester, until: () => picture().sourceWaves.hasSound(id));
    final painter = picture();
    expect(painter.sourceWaves.hasSound(id), isTrue);
    final target = .42 * painter.axis.perFrame * painter.fps;
    expect(target, greaterThan(bar.hScroll.position.viewportDimension));
    bar.hScroll.jumpTo(target);
    await tester.pump();
    await settleFrb(tester);
    final current = picture();
    expect(current.sourceWaves, same(painter.sourceWaves));
    final rect = tester.getSize(laneOf(session.top));
    final pixels = await tester.runAsync(() async {
      final recorder = PictureRecorder();
      final canvas = Canvas(recorder)..translate(-target, 0);
      final box = Offset.zero & rect;
      current.sourceWaves.paint(canvas, id, box, target, target + 32,
          1 / (current.axis.perFrame * current.fps), 0, 0, current.look.m.ink);
      final picture = recorder.endRecording();
      final image = await picture.toImage(32, rect.height.ceil());
      final data = await image.toByteData(format: ImageByteFormat.rawRgba);
      image.dispose();
      picture.dispose();
      return data!.buffer.asUint8List();
    });
    expect(pixels!.any((value) => value != 0), isTrue);
  });

  test('a placed sound keeps its identity through gain, split and nesting without a second copy', () async {
    final p = freshProject();
    final project = p.state.project!;
    final audio = project.importFootage(path: toneWavFile());
    final comp = project.newComposition(name: 'Programme');
    comp.addFootageLayer(footage: audio);
    final native = comp.getLayers().single;
    final placed = native.getClips().single;
    expect(placed.source, audio.internalid);
    expect(comp.cutMatchFrame(layer: native, frame: 2)?.footage, audio);
    native.setClipGain(clip: placed.id, db: -6);
    expect(native.getClips().single.id, placed.id);
    expect(native.getClips().single.gainDb, -6);
    project.undo();
    expect(native.getClips().single.id, placed.id);
    expect(native.getClips().single.gainDb, 0);
    final row = comp.getModel().layers.single;
    expect(row.cutInfo, isNull);
    expect(row.info.clips.single.id, placed.id);
    native.cutClipAt(frame: 3);
    final parts = native.getClips();
    expect(parts, hasLength(2));
    expect(parts.map((c) => c.source).toSet(), {audio.internalid});
    final source = project.newComposition(name: 'Mix');
    final picture = source.addSequenceLayer();
    source.cutPlaceComp(target: picture, comp: comp, atFrame: 0);
    final before = source.getLayers();
    expect(before, hasLength(2));
    final original = picture.getClips().single;
    final mate = before.singleWhere((l) => l != picture);
    final sound = mate.getClips().single;
    expect(sound.id, isNot(original.id));
    expect(sound.source, original.source);
    expect(original.componentLink, isNotNull);
    expect(sound.componentLink, original.componentLink);
    expect(await picture.hasAudio(), isFalse);
    expect(await mate.hasAudio(), isTrue);
    await expectLater(picture.detachAudio(), throwsA(isA<BridgeError>()));
    expect(source.getLayers(), before);
    mate.setClipGain(clip: sound.id, db: -9);
    expect(picture.getClips().single.gainDb, 0);
    expect(mate.getClips().single.gainDb, -9);
    project.undo();
    expect(mate.getClips().single.gainDb, 0);
    project.undo();
    expect(source.getLayers(), [picture]);
    expect(picture.getClips(), isEmpty);
    project.redo();
    expect(picture.getClips().single.id, original.id);
    expect(mate.getClips().single.id, sound.id);
  });

  testWidgets('Cut builds the sound of an audio layer placed on another page',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final audio = project.importFootage(path: toneWavFile());
    final scene = project.newComposition(name: 'Audio');
    scene.addFootageLayer(footage: audio);
    final row = scene.getLayers().single;
    final id = row.internallayerId.toString();
    final clip = row.getClips().single.id.toString();
    p.uiState.setSelectedComp(scene);
    p.uiState.model.refresh();
    await tester.pumpWidget(hostPanel(
      child: const CutTimelinePanelFrb(), state: p.state, uiState: p.uiState,
    ));
    bool hasWave() => tester.widgetList<CustomPaint>(find.byType(CustomPaint))
        .map((paint) => paint.painter)
        .whereType<CutTrackPainter>()
        .any((painter) => painter.track.id == id && painter.sourceWaves.hasSound(clip));
    await settleFrb(tester, until: hasWave);
    expect(hasWave(), isTrue);
  });

  testWidgets('A region edit keeps the wave before its edge throughout the wipe',
      (tester) async {
    final p = freshProject(), project = p.state.project!;
    final comp = project.newComposition(name: 'Region');
    final footage = project.importFootage(path: toneWavFile());
    comp.addFootageLayer(footage: footage);
    final layer = comp.getLayers().single;
    for (final frame in [5, 10, 15]) {
      expect(comp.cutRazor(layers: [layer], atFrame: frame, linked: true),
          BridgeCutResult.done);
    }
    p.uiState.setSelectedComp(comp);
    p.uiState.activePane.value = Panel.cutTimeline.pane();
    await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(),
        animationLevel: AnimationLevel.all,
        state: p.state,
        uiState: p.uiState));
    for (var i = 0; i < 3; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.equal);
      await tester.pumpAndSettle();
    }
    for (final ripple in [false, true]) {
      final original = layer.getClips()[1];
      await settleFrb(tester, until: () => painterOf(tester, layer)
          .sourceWaves.contains(original.id.toString()));
      expect(painterOf(tester, layer).sourceWaves.contains(original.id.toString()), isTrue);
      p.uiState.cutTimeSelection.value =
          (comp: comp.internalid, start: 8, end: 17);
      await tester.pumpAndSettle();
      expect(ripple ? p.uiState.cutClaim!() : p.uiState.deleteClaim!(), isTrue);
      await tester.pump();
      final painter = painterOf(tester, layer);
      final motion = painter.motion!;
      final kept = painter.track.clips[1];
      expect(motion.waveOrigin(kept, painter.fps), (original.id.toString(), 0.0));
      expect(motion.keptPrefix(original), 3);
      expect(painter.sourceWaves.contains(original.id.toString()), isTrue);
      await tester.pumpAndSettle();
      expect(painter.sourceWaves.contains(original.id.toString()), isFalse);
      p.state.undo();
      await tester.pump();
      expect(motion.waveOrigin(original, painter.fps), (kept.id.toString(), 0.0));
      await tester.pumpAndSettle();
    }
  });

  testWidgets(
      'Cut scrubs while C is held, scales track height, and inserts a cut region',
      (tester) async {
    final p = freshProject(), project = p.state.project!;
    final comp = project.newComposition(name: 'Cut controls');
    final footage = project.importFootage(path: toneWavFile());
    comp.addFootageLayer(footage: footage);
    final layer = comp.getLayers().single;
    p.uiState.setSelectedComp(comp);
    p.uiState.activePane.value = Panel.cutTimeline.pane();
    await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(),
        state: p.state,
        uiState: p.uiState));
    await settleFrb(tester);
    final lane = tester.getRect(find.byKey(const ValueKey('ctl-lane-pointer')));
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    final axis = tester.widget<TimelineRuler>(find.byType(TimelineRuler)).axis;
    final left = axis.frameAt(90), right = axis.frameAt(145);
    writeMarkers(comp, [
      for (final frame in [left, right])
        BridgeMarker(
          id: const Uuid().v4obj(),
          time: comp.timeOfFrame(frame: frame),
          label: 'Cut',
          isBeat: false,
        ),
    ]);
    p.uiState.model.refresh();
    await tester.pump();
    Offset near(int frame, double dx) =>
        lane.topLeft + Offset(axis.xOf(frame) + dx, 10);
    await mouse.addPointer(location: lane.topLeft + const Offset(20, 10));
    await mouse.moveTo(lane.topLeft + const Offset(70, 10));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.keyC);
    final first = p.uiState.playheadFrame.value;
    await mouse.moveTo(near(left, -4));
    expect(p.uiState.playheadFrame.value, inExclusiveRange(first, left));
    await mouse.moveTo(near(left, 4));
    await tester.pump();
    expect(p.uiState.playheadFrame.value, left);
    expect(find.byKey(const ValueKey('tl-latched-marker')), findsOneWidget);
    await mouse.moveTo(near(left, 3));
    expect(p.uiState.playheadFrame.value, greaterThan(left));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.keyC);
    final released = p.uiState.playheadFrame.value;
    await mouse.moveTo(lane.topLeft + const Offset(190, 10));
    expect(p.uiState.playheadFrame.value, released);
    p.uiState.scrubTo(0);
    await mouse.removePointer();
    final drag = await tester.createGesture(
        kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await drag.addPointer(location: near(right, 4));
    final anchor = near(right, 4);
    await drag.down(anchor);
    await drag.moveTo(near(left, 4));
    await tester.pump();
    expect(find.byKey(const ValueKey('tl-latched-marker')), findsNothing);
    await drag.moveTo(near(left, -4));
    await tester.pump();
    expect(find.byKey(const ValueKey('tl-latched-marker')), findsOneWidget);
    await drag.up();
    expect(p.uiState.activeCutTimeSelection,
        (comp: comp.internalid, start: left, end: axis.frameAt(anchor.dx - lane.left)));
    await tester.pump();
    expect(find.byKey(const ValueKey('tl-latched-marker')), findsNothing);
    final head = axis.frameAt(115);
    p.uiState.scrubTo(head);
    await drag.down(near(left, 4));
    await drag.moveTo(near(head, 4));
    await drag.up();
    expect(p.uiState.activeCutTimeSelection?.end, head);
    await drag.down(anchor);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await drag.moveTo(near(left, -4));
    await drag.up();
    expect(p.uiState.activeCutTimeSelection?.start, lessThan(left));
    await tester.sendEventToBinding(PointerScrollEvent(
        position: lane.topLeft + const Offset(50, 10),
        scrollDelta: const Offset(0, -100)));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pump();
    expect(p.uiState.cutTrackHeights[comp.internalid.toString()]!.values,
        isNotEmpty);
    final end = layer.getClips().single.endFrame;
    final a = end ~/ 4, b = end ~/ 2;
    p.uiState.scrubTo(b + 1);
    p.uiState.cutTimeSelection.value =
        (comp: comp.internalid, start: a, end: b);
    expect(p.uiState.cutClaim!(), isTrue);
    expect(p.uiState.playheadFrame.value, a + 1);
    expect(layer.getClips().last.endFrame, end - (b - a));
    project.undo();
    await settleFrb(tester);
    expect(p.uiState.playheadFrame.value, b + 1);
    project.redo();
    await settleFrb(tester);
    expect(p.uiState.playheadFrame.value, a + 1);
    p.uiState.scrubTo(a);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(layer.getClips().map((c) => (c.startFrame, c.endFrame)),
        unorderedEquals([(0, a), (a, b), (b, end)]));
    expect(p.uiState.playheadFrame.value, b);
    await drag.removePointer();
    await settleFrb(tester);
  });

  Offset onBody(WidgetTester tester, LayerReference layer, BridgeClip clip,
      {double fromRight = 0}) {
    final box = clipBox(tester, layer, clip);
    return Offset(
        fromRight > 0 ? box.right - fromRight : box.center.dx, box.bottom - 6);
  }

  testWidgets('Alt-drag copies a linked pair to new tracks without replacing its source',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState, project = session.state.project!;
    final child = project.newComposition(name: 'Child');
    child.addFootageLayer(footage: project.importFootage(path: toneWavFile()));
    final comp = project.newComposition(name: 'Programme');
    final video = comp.addPrecompLayer(comp: child);
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.activePane.value = Panel.cutTimeline.pane();
    ui.model.refresh();
    tester.view.physicalSize = const Size(1280, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(child: const CutTimelinePanelFrb(),
        state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    final source = painterOf(tester, video).track.clips.single;
    final original = comp.getLayers().map((row) => row.internallayerId).toList();
    expect(original, hasLength(2));
    final box = clipBox(tester, video, source).intersect(tester.getRect(laneOf(video)));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    final drag = await tester.startGesture(Offset(box.center.dx, box.bottom - 8));
    await tester.pump();
    await drag.moveBy(Offset(0, -box.height - 12));
    await tester.pump();
    final preview = painterOf(tester, video).drag.value!;
    expect(preview.copy, isTrue);
    expect(preview.clips, hasLength(2));
    await drag.up();
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    await tester.pumpAndSettle();
    expect(comp.getLayers(), hasLength(4));
    final clips = ui.model.heldCutLayers.expand((e) => e.info.clips).toList();
    expect(clips.map((clip) => clip.id).toSet(), hasLength(4));
    expect(clips.map((clip) => clip.link).toSet(), hasLength(2));
    expect(clips.where((clip) => clip.id == source.id).single.link, source.link);
    project.undo();
    expect(comp.getLayers().map((row) => row.internallayerId), original);
    project.redo();
    expect(comp.getLayers(), hasLength(4));
  });

  testWidgets('a slipped clip draws its new sound', (tester) async {
    final p = await mountClips(tester);
    BridgeClip clip() => p.top.getClips().single;
    p.top.trimClip(
        clip: clip().id, startFrame: 5, endFrame: clip().endFrame - 5);
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 8);
    final id = clip().id.toString();
    CutTrackPainter painter() => painterOf(tester, p.top);
    Future<List<int>> drawn() async {
      await settleFrb(tester, until: () => painter().sourceWaves.hasSound(id));
      final current = painter();
      final area = const Rect.fromLTWH(0, 0, 160, 48);
      final recorder = PictureRecorder();
      current.sourceWaves.paint(Canvas(recorder), id, area, 0, area.width,
          (clip().endFrame - clip().startFrame) / current.fps / area.width,
          0, 0, current.look.m.ink);
      final picture = recorder.endRecording();
      final pixels = await tester.runAsync(() async {
        final image = await picture.toImage(160, 48);
        final data = await image.toByteData(format: ImageByteFormat.rawRgba);
        image.dispose();
        return data!.buffer.asUint8List();
      });
      picture.dispose();
      return pixels!;
    }
    final before = await drawn();
    expect(before.any((b) => b != 0), isTrue);
    final at = clip().sourceIn;

    final result = p.ui.selectedComp!
        .cutSlip(clip: clip().id, byFrames: 3, linked: false);
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 8);
    expect(clip().sourceIn, isNot(at), reason: '$result');
    expect(await drawn(), isNot(orderedEquals(before)));
  });

  testWidgets('an edge drag trims the clip', (tester) async {
    final p = await mountClips(tester);
    final before = p.top.getClips().single;

    final gesture =
        await tester.startGesture(onBody(tester, p.top, before, fromRight: 4));
    await tester.pump();
    await gesture.moveBy(const Offset(-100, 0));
    await tester.pump();
    await gesture.up();
    await settleFrb(tester, minRounds: 3);

    final after = p.top.getClips().single;
    expect(after.startFrame, before.startFrame,
        reason: 'a trim at one end leaves the other where it was');
    expect(after.endFrame, lessThan(before.endFrame));
  });

  testWidgets('Add audio effect reaches every picked clip', (tester) async {
    final p = await mountClips(tester);
    p.top.cutClipAt(frame: p.top.getClips().single.endFrame ~/ 2);
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 4);
    final clips = p.top.getClips();
    await tester.tapAt(onBody(tester, p.top, clips.first));
    await tester.pump(kDoubleTapTimeout);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.tapAt(onBody(tester, p.top, clips.last));
    await tester.pump(kDoubleTapTimeout);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.tapAt(onBody(tester, p.top, clips.last),
        buttons: kSecondaryMouseButton);
    await tester.pumpAndSettle();
    final effects = find.byKey(const ValueKey('ctl-menu-add-audio-effect'));
    await tester.ensureVisible(effects);
    await tester.tap(effects);
    await tester.pumpAndSettle();
    await tester.tap(find
        .byWidgetPredicate((w) =>
            w.key is ValueKey<String> &&
            (w.key! as ValueKey<String>).value.startsWith('audio-add-effect-'))
        .first);
    await settleFrb(tester, minRounds: 4);
    for (final clip in clips) {
      expect(p.top.getClipEffects(clip: clip.id, onCompClock: false),
          hasLength(1));
    }

    p.ui.playheadFrame.value = (clips.last.startFrame + clips.last.endFrame) ~/ 2;
    await tester.pump();
    await tester.tapAt(onBody(tester, p.top, clips.last),
        buttons: kSecondaryMouseButton);
    await tester.pumpAndSettle();
    await tester
        .tap(find.byKey(const ValueKey('ctl-menu-split')));
    await settleFrb(tester, minRounds: 4);
    expect(p.top.getClips(), hasLength(3));
  });

  testWidgets('a corner drag fades the clip in', (tester) async {
    final p = await mountClips(tester);
    final before = p.top.getClips().single;
    expect(before.fadeIn.seconds, 0, reason: 'a fresh clip does not fade');

    final box = clipBox(tester, p.top, before);
    final gesture = await tester.startGesture(box.topLeft + const Offset(2, 5));
    await tester.pump();
    await gesture.moveBy(const Offset(90, 0));
    await tester.pump();
    expect(painterOf(tester, p.top).drag.value?.fade, isTrue);
    await gesture.up();
    await settleFrb(tester, minRounds: 3);

    final after = p.top.getClips().single;
    expect(after.fadeIn.seconds, greaterThan(0),
        reason: 'the corner was dragged inward and no fade was written');
    expect(after.startFrame, before.startFrame,
        reason: 'a fade is not a trim: the clip is where it was');
    await tester.tapAt(Offset(box.left + 25, box.bottom - 6),
        kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('ctl-fade-custom')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('atl-fade-preset-slow')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('atl-fade-apply')));
    await settleFrb(tester, minRounds: 3);
    final edited = p.top.getClips().single;
    expect(edited.fadeIn.shape, const BridgeClipFadeShape.slow());
    expect(edited.fadeIn.seconds, closeTo(after.fadeIn.seconds, 0.0005));

    final cut = (edited.startFrame + edited.endFrame) ~/ 2;
    p.top.cutClipAt(frame: cut);
    p.ui.model.refresh();
    await tester.pumpAndSettle();
    final edge = clipBox(tester, p.top, p.top.getClips().last).topLeft;
    for (final side in [-1.0, 1.0]) {
      final handle = await tester.startGesture(edge + Offset(side * 5.5, 5));
      await handle.moveBy(Offset(side * 45, 0));
      await tester.pump();
      expect(painterOf(tester, p.top).drag.value?.fade, side > 0);
      await handle.up();
      await tester.pumpAndSettle();
      final halves = p.top.getClips();
      expect(halves.first.endFrame, cut);
      expect(halves.last.startFrame, cut);
      expect(halves.first.fadeOut.seconds, greaterThan(0));
      expect(halves.last.fadeIn.seconds, side < 0 ? equals(0) : greaterThan(0));
    }
  });

  testWidgets('a drag on the gain line writes the clip gain once',
      (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    expect(clip.gainDb, 0,
        reason: 'a fresh clip plays at the level it was cut at');
    expect(
        find.byKey(ValueKey<String>('tl-volume-band-${p.top.internallayerId}')),
        findsNothing,
        reason: 'an audio track has no band on its lane either');
    p.top.setClipFade(
      clip: clip.id,
      fadeIn:
          const BridgeClipFade(seconds: 0.2, shape: BridgeClipFadeShape.fast()),
    );
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 3);

    final box = clipBox(tester, p.top, clip);
    Offset line() => Offset(box.center.dx, box.top +
        audioClipGainY(p.top.getClips().single.gainDb, box.height));
    final wasTop = line().dy;
    const write = 'layer_reference_set_clip_gain';
    calls
      ..reset()
      ..counting = true;
    final gesture = await tester.startGesture(line());
    await tester.pump();
    for (var i = 0; i < 4; i++) {
      await gesture.moveBy(const Offset(0, 6));
      await tester.pump();
    }
    expect(calls.byName[write] ?? 0, 0,
        reason: 'a pointer move wrote the gain, so a drag is as many undo '
            'steps as it has pixels:\n${calls.ranking()}');
    expect(painterOf(tester, p.top).gain.value?.db, lessThan(0));
    await gesture.up();
    await settleFrb(tester, minRounds: 3);
    calls.counting = false;
    expect(calls.byName[write] ?? 0, 1,
        reason: 'the drag is staged in Dart and written once, on release:\n'
            '${calls.ranking()}');
    expect(p.top.getClips().single.gainDb, lessThan(0),
        reason: 'the line was pulled down and the clip is no quieter');
    expect(line().dy, greaterThan(wasTop));
    expect(p.top.getClips().single.fadeIn.seconds, closeTo(0.2, 0.001));

    // The line takes every press that lands on it, so the clip's own menu has
    // to be reachable through it.
    final menu = await tester.startGesture(line(),
        kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await menu.up();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('ctl-menu-split')),
        findsOneWidget,
        reason: 'a right click on the gain line found no way to the clip menu');
    closeLumitPopups();
    await tester.pumpAndSettle();
  });

  testWidgets('the razor cuts a clip where it is clicked', (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    p.ui.tools.select(ToolMode.razor);
    await tester.pump();

    await tester.tapAt(onBody(tester, p.top, clip));
    await settleFrb(tester, minRounds: 3);

    expect(p.top.getClips().length, 2,
        reason: 'a razor click on a track makes an edit point, not two layers');
  });

  testWidgets('a razor click that slips still cuts where it was pressed',
      (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    p.ui.tools.select(ToolMode.razor);
    await tester.pump();

    final gesture = await tester.startGesture(onBody(tester, p.top, clip));
    await gesture.moveBy(const Offset(8, 0));
    await gesture.up();
    await settleFrb(tester, minRounds: 3);

    final halves = p.top.getClips();
    expect(halves.length, 2);
    expect(halves.map((c) => c.startFrame), contains(clip.startFrame));
    expect(halves.map((c) => c.endFrame), contains(clip.endFrame));
  });

  testWidgets('an edge dragged past the other end leaves one frame',
      (tester) async {
    final p = await mountClips(tester);
    final before = p.top.getClips().single;
    final gesture =
        await tester.startGesture(onBody(tester, p.top, before, fromRight: 4));
    await tester.pump();
    await gesture.moveBy(const Offset(-900, 0));
    await tester.pump();
    await gesture.up();
    await settleFrb(tester, minRounds: 3);

    final after = p.top.getClips().single;
    expect(after.startFrame, before.startFrame);
    expect(after.endFrame, before.startFrame + 1);
  });

  testWidgets('a clip dragged on to a track nobody has cut joins it',
      (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    final other = p.bottom.getClips().single;
    final from = onBody(tester, p.top, clip);
    final to = onBody(tester, p.bottom, other);
    final width = clipBox(tester, p.bottom, other).width;
    final gesture = await tester.startGesture(from);
    await tester.pump();
    await gesture.moveBy(Offset(width, to.dy - from.dy));
    await tester.pump();
    await gesture.up();
    await settleFrb(tester, minRounds: 4);

    expect(p.top.getClips(), isEmpty);
    expect(p.bottom.getClips().map((c) => c.id), unorderedEquals([clip.id, other.id]));
    expect(p.ui.model.layers, hasLength(2));
  });

  testWidgets('footage dropped on a track becomes a clip on it',
      (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    final box =
        clipBox(tester, p.top, clip);

    tester
        .widget<DragTarget<Object>>(find.byType(DragTarget<Object>).first)
        .onAcceptWithDetails!(DragTargetDetails<Object>(
      data: FootageDragData([p.wav], 'tone'),
      offset: Offset(box.right + 20, box.center.dy),
    ));
    await settleFrb(tester, minRounds: 6);

    expect(p.top.getClips().length, 2,
        reason: 'the drop landed on a track, so it is a clip and not a layer');
    expect(p.ui.model.layers.length, 2, reason: 'and no new layer was made');
  });

  testWidgets('footage dropped on a track goes end to end, from the playhead '
      'on its head, and nowhere on a locked one', (tester) async {
    final p = await mountClips(tester, duration: const BridgeRational(num: 9, den: 1));
    final clip = p.top.getClips().single;
    final box = clipBox(tester, p.top, clip);
    Future<void> drop(double x) async {
      tester
          .widget<DragTarget<Object>>(find.byType(DragTarget<Object>).first)
          .onAcceptWithDetails!(DragTargetDetails<Object>(
        data: FootageDragData([p.wav, p.wav], 'tone'),
        offset: Offset(x, box.center.dy),
      ));
      await settleFrb(tester, minRounds: 6);
    }

    List<BridgeClip> made() => [
          for (final c in p.top.getClips())
            if (c.id != clip.id) c,
        ]..sort((a, b) => a.startFrame.compareTo(b.startFrame));
    p.ui.playheadFrame.value = 100;
    await drop(box.left - 30);
    expect(made(), hasLength(2));
    expect(made().first.startFrame, 100);
    expect(made().last.startFrame, made().first.endFrame);

    p.top.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
    p.ui.model.refresh();
    await settleFrb(tester);
    await drop(box.right + 20);
    expect(made(), hasLength(2));
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      'a drag that crosses a track moves the clip there, beside a '
      'time selection started on empty ground', (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    final box =
        clipBox(tester, p.top, clip);
    final ground = Offset(box.right + 40, box.center.dy);
    final original = p.ui.timelineClipIds.value;
    final boxDrag = await tester.startGesture(ground, kind: PointerDeviceKind.mouse);
    await boxDrag.moveBy(const Offset(-52, 4));
    await tester.pump();
    expect(p.ui.timelineClipIds.value, contains(clip.id.toString()));
    await boxDrag.moveBy(const Offset(40, 0));
    await tester.pump();
    expect(p.ui.timelineClipIds.value, isEmpty);
    await boxDrag.moveBy(const Offset(-40, 0));
    await tester.pump();
    expect(p.ui.timelineClipIds.value, contains(clip.id.toString()));
    await boxDrag.cancel();
    await tester.pumpAndSettle();
    expect(p.ui.timelineClipIds.value, original);
    final cancelled = await tester.startGesture(ground,
        kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await cancelled.moveBy(const Offset(80, 0));
    await cancelled.cancel();
    await tester.pump();
    expect(p.ui.activeCutTimeSelection, isNull);
    final time = await tester.startGesture(ground,
        kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await time.moveBy(const Offset(80, 20));
    await time.up();
    await tester.pump();
    final range = p.ui.activeCutTimeSelection;
    expect(range, isNotNull);
    expect(range!.end, greaterThan(range.start));

    final other = p.bottom.getClips().single;
    final target = clipBox(tester, p.bottom, other);
    final from = onBody(tester, p.top, clip);
    final gesture = await tester.startGesture(from);
    await tester.pump();
    await gesture.moveBy(Offset(18, target.center.dy - from.dy));
    await tester.pump();
    final vertical = painterOf(tester, p.top).drag.value!;
    expect(vertical.destination, isNotNull);
    expect(vertical.shift, 0);
    expect(vertical.sub, 0);
    await gesture.moveBy(const Offset(20, 0));
    await gesture.moveBy(const Offset(-37, 0));
    await gesture.moveBy(const Offset(16, 0));
    await tester.pump();
    final released = painterOf(tester, p.top).drag.value!;
    expect(released.shift + released.sub, greaterThan(0));
    await gesture.moveBy(Offset(box.width * .6 - 17, 0));
    await tester.pump();
    await gesture.up();
    await settleFrb(tester, minRounds: 4);

    expect(p.top.getClips(), isEmpty);
    expect(p.ui.cutClip.value, (layer: p.bottom, clip: clip.id));
    expect(p.ui.model.layers.length, 2,
        reason: 'moving the last clip keeps its layer and its mix');
    expect(p.bottom.getClips().map((item) => item.id), unorderedEquals([clip.id, other.id]),
        reason: 'and landed on the one below, over what was already there');
  });

  testWidgets('the audio clip menu bypasses its stack and offers audio plugins',
      (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    final sound = listEffects().where((e) => e.category == 'audio');
    expect(sound, isNotEmpty);
    p.top.addClipEffect(clip: clip.id, name: sound.first.name);
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 3);
    Future<void> menu() async {
      await tester.tapAt(onBody(tester, p.top, clip),
          kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
      await tester.pumpAndSettle();
      expect(lumitPopupOpen, isTrue);
    }
    await menu();
    final bypass = find.byKey(const ValueKey('ctl-menu-bypass-fx'));
    await tester.ensureVisible(bypass);
    await tester.tap(bypass);
    await settleFrb(tester, minRounds: 3);
    expect(p.top.getClips().single.fx, isFalse);
    await menu();
    final effects = find.byKey(const ValueKey('ctl-menu-add-audio-effect'));
    await tester.ensureVisible(effects);
    await tester.tap(effects);
    await tester.pumpAndSettle();
    for (final effect in sound) {
      expect(find.byKey(ValueKey('audio-add-effect-${effect.name}')), findsOneWidget);
    }
    expect(find.byKey(const ValueKey('audio-add-effect-blur')), findsNothing);
    closeLumitPopups();
    await tester.pump();
  });

  testWidgets('a picked Volume key stays picked when another is undone',
      (tester) async {
    final p = await mount(tester);
    final layer = p.comp
        .getLayers()
        .firstWhere((l) => l.internallayerId.toString() == p.music);
    BridgeScalar at(List<int> seconds) => BridgeScalar.keyframed([
          for (final s in seconds)
            BridgeKeyframe(
              time: BridgeRational(num: s, den: 1),
              value: -s.toDouble(),
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]);
    layer.setVolumeDb(value: at([0, 2]));
    layer.setVolumeDb(value: at([0, 1, 2]));
    p.ui.model.refresh();
    await tester.tap(find.byKey(ValueKey('tl-twirl-${p.music}')));
    await settleFrb(tester, minRounds: 2);
    final audio = find.byKey(ValueKey('tl-twirl-${p.music}/audio'));
    if (audio.evaluate().isNotEmpty) {
      await tester.tap(audio);
      await settleFrb(tester, minRounds: 2);
    }
    final key = find.byKey(ValueKey('tl-key-${p.music}/audio/volume#2'));
    await tester.ensureVisible(key);
    await tester.tap(key);
    await tester.pump();
    p.state.project!.undo();
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 2);
    p.ui.activePane.value = Panel.audioTimeline.pane();
    await tester.pump();
    expect(p.ui.deleteClaim?.call(), isTrue);
    await settleFrb(tester, minRounds: 2);
    expect(layer.getInfo().volumeDb, at([0]));
  });

  testWidgets('with both timelines up, Delete reaches the one holding the keys',
      (tester) async {
    final p = await mountClips(tester, beside: const TimelinePanelFrb());
    final clip = p.top.getClips().single;
    await tester.tapAt(onBody(tester, p.top, clip));
    await tester.pump();

    // The layer Timeline mounted last and took the slot; the Audio timeline
    // sits under it in the chain and answers only while it is the focused
    // panel.
    p.ui.activePane.value = Panel.timeline.pane();
    await tester.pump();
    expect(p.ui.deleteClaim?.call() ?? false, isFalse,
        reason:
            'the Timeline has no keys or masks picked, so it takes nothing');
    expect(p.top.getClips(), hasLength(1),
        reason: 'a blurred panel must not answer for the focused one');

    p.ui.activePane.value = Panel.audioTimeline.pane();
    await tester.pump();
    expect(p.ui.deleteClaim?.call() ?? false, isTrue);
    await settleFrb(tester, minRounds: 2);
    expect(p.top.getClips(), isEmpty);
    expect(p.ui.model.layers.length, 2,
        reason: 'the empty layer keeps its mixing controls');
  });

  group('Budgets', () {
    late _Rebuilds rebuilds;

    setUp(() => rebuilds = _Rebuilds()..install());
    tearDown(() => rebuilds.remove());

    int paints(WidgetTester tester, String key) {
      final boundary = tester.renderObject<RenderRepaintBoundary>(
          find.byKey(ValueKey<String>(key)).first);
      return boundary.debugSymmetricPaintCount +
          boundary.debugAsymmetricPaintCount;
    }

    testWidgets('idle: nothing rebuilds and no block repaints', (tester) async {
      await mount(tester);
      final lanesBefore = paints(tester, 'ctl-lane-blocks');
      final outlineBefore = paints(tester, 'ctl-outline-blocks');

      rebuilds
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
      rebuilds
        ..counting = false
        ..remove();

      expect(paints(tester, 'ctl-lane-blocks'), lanesBefore,
          reason: 'a lane block re-recorded with nothing happening to it');
      expect(paints(tester, 'ctl-outline-blocks'), outlineBefore,
          reason: 'an outline block re-recorded with nothing happening to it');
      expect(rebuilds.total, 0,
          reason: 'something rebuilt itself at rest - a polling listener, or a '
              'ticker nobody stopped:\n${rebuilds.ranking()}');
    });

    testWidgets('a scrub repaints the playhead and not the lanes',
        (tester) async {
      final p = await mount(tester);
      // Twirled open, so the lanes carry rows and not only the tracks' own.
      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-${p.music}')));
      await settleFrb(tester, minRounds: 2);
      // This one counts paints, and the framework refuses to end a test with a
      // foundation debug flag still set.
      rebuilds.remove();

      final lanesBefore = paints(tester, 'ctl-lane-blocks');
      final headBefore = paints(tester, 'tl-playhead-layer');
      for (var frame = 1; frame <= 20; frame++) {
        p.ui.playheadFrame.value = frame;
        await tester.pump(const Duration(milliseconds: 16));
      }

      expect(paints(tester, 'ctl-lane-blocks'), lanesBefore,
          reason: 'the lanes were redrawn for a playhead that moved over them');
      expect(paints(tester, 'tl-playhead-layer'), greaterThan(headBefore),
          reason: 'the playhead did not redraw, so nothing was measured');
    });

    testWidgets('a clip drag writes once, on release', (tester) async {
      rebuilds.remove();
      final p = await mountClips(tester);
      final before = p.top.getClips().single;

      final gesture = await tester.startGesture(onBody(tester, p.top, before));
      await tester.pump();
      calls
        ..reset()
        ..counting = true;
      for (var i = 0; i < 4; i++) {
        await gesture.moveBy(const Offset(30, 0));
        await tester.pump();
      }
      expect(calls.writes, 0,
          reason: 'a pointer move wrote to the document, so a drag is as many '
              'undo steps as it has frames:\n${calls.ranking()}');

      await gesture.up();
      await settleFrb(tester, minRounds: 3);
      calls.counting = false;
      expect(calls.writes, 1,
          reason: 'the whole drag is staged in Dart and written once, on '
              'release:\n${calls.ranking()}');
      expect(p.top.getClips().single.startFrame, greaterThan(before.startFrame),
          reason: 'and the clip actually moved');
    });
  });
}
