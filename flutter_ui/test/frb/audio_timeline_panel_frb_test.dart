
import 'dart:io';
import 'dart:ui' show PictureRecorder, ImageByteFormat;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/audio_timeline_fades_frb.dart'
    show ClipFadePainter;
import 'package:lumit_flutter/panels/audio_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart' show CutTrackPainter;
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_lane_bottom_bar_frb.dart';
import 'package:lumit_flutter/panels/timeline_source_wave.dart' show SourceWavePainter;
import 'package:lumit_flutter/panels/timeline_extras_frb.dart'
    show clipFillAlpha, TimelineRuler;
import 'package:lumit_flutter/panels/timeline_panel_frb.dart'
    show TimelinePanelFrb;
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/cut/place/graphics.dart';
import 'package:lumit_flutter/state/dock.dart' show Panel, PanelPane, WorkspacePreset;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/state/comp_time.dart' show writeMarkers;
import 'package:uuid/uuid.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/widgets/controls.dart'
    show SubmenuRow, closeLumitPopups, lumitPopupOpen;

import 'frb_test_support.dart';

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
    'composition_reference_cut_stretch',
    'layer_reference_slide_clip',
    'layer_reference_move_clip',
    'layer_reference_trim_clip',
    'layer_reference_convert_to_sequenced',
  };

  int get writes => _writes.fold(0, (sum, name) => sum + (byName[name] ?? 0));

  void reset() => byName.clear();

  String ranking() {
    final entries = byName.entries.toList()
      ..sort((a, b) => b.value.compareTo(a.value));
    return entries.take(10).map((e) => '${e.value}x ${e.key}').join('\n');
  }

  void _tick(String name) {
    if (counting) byName[name] = (byName[name] ?? 0) + 1;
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

  setUpAll(() => initEngineForTests(handler: calls));

  /// A comp with one of each kind of track: a music layer, which is a track
  /// with a lane of its own, and a precomp that sounds, which is a picture as
  /// well and so is listed faded until its audio is detached.
  Future<({dynamic ui, CompositionReference comp, String music, String nested})>
      mount(WidgetTester tester) async {
    final p = freshProject();
    final wav = p.state.project!.importFootage(path: _toneWavFile());
    final inner = p.state.project!.newComposition(name: 'Music');
    inner.addFootageLayer(footage: wav, asSequence: false);
    final scene = p.state.project!.newComposition(name: 'Scene');
    scene.addFootageLayer(footage: wav, asSequence: false);
    final music = scene.getLayers().single.internallayerId.toString();
    scene.addPrecompLayer(comp: inner);
    final nested = [
      for (final layer in scene.getLayers())
        if (layer.internallayerId.toString() != music)
          layer.internallayerId.toString(),
    ].single;
    p.uiState.setSelectedComp(scene);
    p.uiState.model.refresh();

    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const AudioTimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 600),
    ));
    await tester.pump();
    // The audio and picture probes are real trips into FFmpeg.
    await settleFrb(tester, minRounds: 8);
    return (ui: p.uiState, comp: scene, music: music, nested: nested);
  }

  testWidgets('lists a track per audible layer, and fades the picture row',
      (tester) async {
    final p = await mount(tester);

    expect(find.text(l10n.panelAudioTimeline), findsOneWidget,
        reason: 'the tab strip names this panel, not the Timeline');
    expect(find.byKey(ValueKey<String>('atl-row-${p.music}')), findsOneWidget,
        reason: 'the music layer is a track');
    expect(find.byKey(ValueKey<String>('atl-lane-mode-${p.music}')),
        findsOneWidget,
        reason: 'a track wears the lane-mode chip at the right of its row');
    // The drawn box, not the hit area: the tap takes the row's height so the
    // chip is easy to hit, and the box takes only its text's.
    expect(
        tester
            .getSize(find
                .descendant(
                    of: find
                        .byKey(ValueKey<String>('atl-lane-mode-${p.music}')),
                    matching: find.byType(Container))
                .first)
            .height,
        lessThan(20),
        reason: 'the chip is one line of text tall, not the whole track');
    final placement = p.comp.getLayers()
        .firstWhere((layer) => layer.internallayerId.toString() == p.music)
        .getClips().single;
    expect(find.byKey(ValueKey<String>('atl-clip-${placement.id}')), findsOneWidget);

    expect(find.byKey(ValueKey<String>('atl-row-${p.nested}')), findsOneWidget,
        reason: 'a precomp that sounds is listed');
    expect(
        find.byKey(ValueKey<String>('atl-detach-${p.nested}')), findsOneWidget,
        reason:
            'a picture row wears Detach audio where a track wears its chip');
    expect(
        find.byKey(ValueKey<String>('atl-lane-mode-${p.nested}')), findsNothing,
        reason: 'and it wears one or the other, never both');

    expect(
        find.byKey(ValueKey<String>('tl-volume-band-${p.music}')), findsNothing,
        reason: "the track's Volume is not on this panel's lanes: it keeps "
            'its row under the twirl, and a clip wears its own gain line '
            'in its place');
  });

  testWidgets('the first edit marks the comp mixed, and only the first',
      (tester) async {
    final p = await mount(tester);
    expect(p.comp.soundMix(), isFalse,
        reason: 'looking at a comp writes nothing: the mark is an edit (§2)');

    // Every generated call goes through this handler, so counting is how a
    // second write is caught.
    const mark = 'composition_reference_set_sound_mix';
    calls
      ..reset()
      ..counting = true;
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(calls.byName[mark] ?? 0, 0,
        reason: 'a comp on show was marked, which is an undo step for looking '
            'at it:\n${calls.ranking()}');

    await tester.tap(find.byKey(ValueKey<String>('atl-audible-${p.music}')));
    await settleFrb(tester, minRounds: 3);
    expect(p.comp.soundMix(), isTrue,
        reason: 'the first edit made here is what marks the comp mixed');
    expect(calls.byName[mark] ?? 0, 1);

    await tester.tap(find.byKey(ValueKey<String>('atl-audible-${p.music}')));
    await settleFrb(tester, minRounds: 3);
    calls.counting = false;
    expect(calls.byName[mark] ?? 0, 1,
        reason: 'a comp already marked was marked again, which is an undo '
            'step per edit:\n${calls.ranking()}');
  });

  testWidgets('a press on a track picks its layer and lights the name',
      (tester) async {
    final p = await mount(tester);
    final name = find.byKey(ValueKey<String>('atl-name-${p.music}'));
    final resting = tester.widget<Text>(name).style;

    await tester.tap(name);
    await tester.pump();
    expect(p.ui.selectedLayer.value?.internallayerId.toString(), p.music,
        reason: 'the press is the shell selection, so the Effect controls '
            'panel follows the track');
    expect(tester.widget<Text>(name).style, isNot(resting),
        reason: "a picked track's name reads at full strength");

    // A faded picture row is deaf: its sound is worked on once it has been
    // detached, and until then the row cannot be chosen at all.
    await tester.tap(find.byKey(ValueKey<String>('atl-name-${p.nested}')),
        warnIfMissed: false);
    await tester.pump();
    expect(p.ui.selectedLayer.value?.internallayerId.toString(), p.music,
        reason: 'the faded row took the press it should have ignored');

    final music = p.comp.getLayers().firstWhere(
        (layer) => layer.internallayerId.toString() == p.music);
    music.convertToSequenced();
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 3);
    final clip = music.getClips().single;
    p.ui.selectTimelineClip(music, clip.id);
    await tester.tap(find.byKey(ValueKey<String>('atl-audible-${p.music}')));
    await tester.pump();
    expect(p.ui.cutClip.value?.clip, clip.id);
  });

  /// A **short** comp with two converted tracks, one above the other.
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
    final wav = p.state.project!.importFootage(path: _toneWavFile());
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
    scene.addFootageLayer(footage: wav, asSequence: false);
    scene.addFootageLayer(footage: wav, asSequence: false);
    final layers = scene.getLayers();
    for (final layer in layers) {
      layer.convertToSequenced();
    }
    p.uiState.setSelectedComp(scene);
    p.uiState.model.refresh();

    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: beside == null
          ? const AudioTimelinePanelFrb()
          : Column(children: [
              const Expanded(child: AudioTimelinePanelFrb()),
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

  testWidgets('a source and its marks stay beside the programme across workspaces', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final clip = project.importFootage(path: _toneWavFile());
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

  testWidgets('an Audio razor follows the shared Linked switch', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final audio = project.importFootage(path: _toneWavFile());
    final angles = project.newComposition(name: 'Angles');
    angles.cutInsertGraphic(graphic: BridgeGraphic.rectangle, name: 'Frame', startFrame: 0, endFrame: 20);
    angles.addFootageLayer(footage: audio, asSequence: false);
    angles.getLayers().firstWhere((r) => r.getKind() == BridgeLayerKind.audio).convertToSequenced();
    angles.setMulticam(on_: true);
    final scene = project.newComposition(name: 'Programme');
    expect(scene.cutPlaceComp(comp: angles, atFrame: 0), BridgeCutResult.done);
    final rows = scene.getLayers();
    final sound = rows.firstWhere((r) => r.getKind() == BridgeLayerKind.audio);
    final picture = rows.firstWhere((r) => r.getKind() == BridgeLayerKind.sequence);
    final start = sound.getClips().single;
    expect(start.link, isNotNull);
    expect(start.link, picture.getClips().single.link);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.audio);
    ui.setSelectedComp(scene);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(child: const AudioTimelinePanelFrb(),
        state: session.state, uiState: ui));
    await settleFrb(tester, minRounds: 3);
    Future<void> cut(int frame) async {
      final item = sound.getClips().first;
      final box = tester.getRect(find.byKey(ValueKey('atl-clip-${item.id}')));
      final where = Offset(box.left + box.width * frame / (item.endFrame - item.startFrame), box.bottom - 6);
      ui.tools.select(ToolMode.razor);
      await tester.pump();
      await tester.tapAt(where);
      await settleFrb(tester, minRounds: 3);
    }
    await cut(start.endFrame ~/ 2);
    expect(sound.getClips(), hasLength(2));
    expect(picture.getClips().map((c) => (c.startFrame, c.endFrame, c.link)),
        sound.getClips().map((c) => (c.startFrame, c.endFrame, c.link)));
    ui.cutLinked.value = false;
    await cut(sound.getClips().first.endFrame ~/ 2);
    expect(sound.getClips(), hasLength(3));
    expect(picture.getClips(), hasLength(2));
  });

  testWidgets('scrolling draws the newly visible part of a source waveform',
      (tester) async {
    final session = await mountClips(tester);
    final id = session.top.getClips().single.id.toString();
    final wave = find.byKey(ValueKey<String>('atl-clip-wave-$id'));
    final painting = find.descendant(of: wave, matching: find.byType(CustomPaint)).first;
    SourceWavePainter picture() => tester.widget<CustomPaint>(painting).painter! as SourceWavePainter;
    final bar = tester.widget<LaneBottomBar>(find.byType(LaneBottomBar));
    bar.onZoomLive(32);
    await tester.pump();
    await settleFrb(tester, until: () => picture().views.hasSound(id));
    final painter = picture();
    expect(painter.views.hasSound(id), isTrue);
    final target = .30 / painter.step;
    expect(target, greaterThan(bar.hScroll.position.viewportDimension));
    bar.hScroll.jumpTo(target);
    await tester.pump();
    await settleFrb(tester);
    final current = picture();
    expect(current.views, same(painter.views));
    final rect = tester.getSize(painting);
    final pixels = await tester.runAsync(() async {
      final recorder = PictureRecorder();
      current.paint(Canvas(recorder)..translate(current.contentLeft - target, 0), rect);
      final picture = recorder.endRecording();
      final image = await picture.toImage(32, rect.height.ceil());
      final data = await image.toByteData(format: ImageByteFormat.rawRgba);
      image.dispose();
      picture.dispose();
      return data!.buffer.asUint8List();
    });
    expect(pixels!.any((value) => value != 0), isTrue);
  });

  test('a placed sound keeps its identity through gain, split, undo and detaching a sequence', () async {
    final p = freshProject();
    final project = p.state.project!;
    final audio = project.importFootage(path: _toneWavFile());
    final comp = project.newComposition(name: 'Programme');
    comp.addFootageLayer(footage: audio, asSequence: false);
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
    expect(comp.getModel().layers.single.cutInfo, isNotNull);
    native.cutClipAt(frame: 3);
    final parts = native.getClips();
    expect(parts, hasLength(2));
    expect(parts.map((c) => c.source).toSet(), {audio.internalid});
    final source = project.newComposition(name: 'Mix');
    final picture = source.addSequenceLayer();
    source.cutPlaceComp(target: picture, comp: comp, atFrame: 0);
    final original = picture.getClips().single;
    final detached = await picture.detachAudio();
    final sound = detached.getClips().single;
    expect(sound.id, isNot(original.id));
    expect(sound.source, original.source);
    detached.setClipGain(clip: sound.id, db: -9);
    expect(picture.getClips().single.gainDb, 0);
    expect(detached.getClips().single.gainDb, -9);
    project.undo();
    project.undo();
    expect(source.getLayers(), [picture]);
    expect(picture.getClips().single.id, original.id);
  });

  testWidgets('Cut builds the sound of an audio layer placed on another page',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final audio = project.importFootage(path: _toneWavFile());
    final scene = project.newComposition(name: 'Audio');
    scene.addFootageLayer(footage: audio, asSequence: false);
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

  testWidgets(
      'Cut scrubs while C is held, scales track height, and inserts a cut region',
      (tester) async {
    final p = freshProject(), project = p.state.project!;
    final comp = project.newComposition(name: 'Cut controls');
    final footage = project.importFootage(path: _toneWavFile());
    comp.addFootageLayer(footage: footage, asSequence: false);
    final layer = comp.getLayers().single;
    layer.convertToSequenced();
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
    final anchor = near(right, 4);
    await mouse.down(anchor);
    await mouse.moveTo(near(left, 4));
    await tester.pump();
    expect(find.byKey(const ValueKey('tl-latched-marker')), findsNothing);
    await mouse.moveTo(near(left, -4));
    await tester.pump();
    expect(find.byKey(const ValueKey('tl-latched-marker')), findsOneWidget);
    await mouse.up();
    expect(p.uiState.activeCutTimeSelection,
        (comp: comp.internalid, start: left, end: axis.frameAt(anchor.dx - lane.left)));
    await tester.pump();
    expect(find.byKey(const ValueKey('tl-latched-marker')), findsNothing);
    final head = axis.frameAt(115);
    p.uiState.scrubTo(head);
    await mouse.down(near(left, 4));
    await mouse.moveTo(near(head, 4));
    await mouse.up();
    expect(p.uiState.activeCutTimeSelection?.end, head);
    await mouse.down(anchor);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await mouse.moveTo(near(left, -4));
    await mouse.up();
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
    p.uiState.scrubTo(1);
    p.uiState.cutTimeSelection.value =
        (comp: comp.internalid, start: a, end: b);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(p.uiState.playheadFrame.value, a);
    expect(layer.getClips().last.endFrame, end - (b - a));
    project.undo();
    await settleFrb(tester);
    expect(p.uiState.playheadFrame.value, 1);
    project.redo();
    await settleFrb(tester);
    expect(p.uiState.playheadFrame.value, a);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(layer.getClips().map((c) => (c.startFrame, c.endFrame)),
        unorderedEquals([(0, a), (a, b), (b, end)]));
    expect(p.uiState.playheadFrame.value, b);
    await mouse.removePointer();
    await settleFrb(tester);
  });

  /// A point on a clip's box that is the clip's own: below the header strip,
  /// and clear of the gain line, which lies at the top of the box until it is
  /// pulled down.
  Offset onBody(WidgetTester tester, BridgeClip clip, {double fromRight = 0}) {
    final box =
        tester.getRect(find.byKey(ValueKey<String>('atl-clip-${clip.id}')));
    return Offset(
        fromRight > 0 ? box.right - fromRight : box.center.dx, box.bottom - 6);
  }

  double fillAlpha(WidgetTester tester, BridgeClip clip) {
    final box = tester.widget<Container>(find
        .descendant(
          of: find.byKey(ValueKey<String>('atl-clip-${clip.id}')),
          matching: find.byType(Container),
        )
        .first);
    return (box.decoration! as BoxDecoration).color!.a;
  }

  testWidgets('an edge drag trims the clip', (tester) async {
    final p = await mountClips(tester);
    final before = p.top.getClips().single;

    final gesture =
        await tester.startGesture(onBody(tester, before, fromRight: 4));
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

  testWidgets('a corner drag fades the clip in', (tester) async {
    final p = await mountClips(tester);
    final before = p.top.getClips().single;
    expect(before.fadeIn.seconds, 0, reason: 'a fresh clip does not fade');

    final corner = find.byKey(ValueKey<String>('atl-fade-in-${before.id}'));
    expect(corner, findsOneWidget,
        reason: 'each top corner carries the handle that drags its fade');
    final gesture = await tester.startGesture(tester.getCenter(corner));
    await tester.pump();
    await gesture.moveBy(const Offset(90, 0));
    await tester.pump();
    expect(
        find.byKey(const ValueKey<String>('atl-fade-readout')), findsOneWidget,
        reason: 'the length of the fade shows while it is being dragged');
    await gesture.up();
    await settleFrb(tester, minRounds: 3);

    final after = p.top.getClips().single;
    expect(after.fadeIn.seconds, greaterThan(0),
        reason: 'the corner was dragged inward and no fade was written');
    expect(after.startFrame, before.startFrame,
        reason: 'a fade is not a trim: the clip is where it was');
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
        reason: 'a converted track has no band on its lane either');
    p.top.setClipFade(
      clip: clip.id,
      fadeIn:
          const BridgeClipFade(seconds: 0.2, shape: BridgeClipFadeShape.fast()),
    );
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 3);

    final lane =
        find.byKey(ValueKey<String>('atl-fades-${p.top.internallayerId}'));
    double rampTop() =>
        (tester.widget<CustomPaint>(lane).painter! as ClipFadePainter)
            .topOf(clip.id.toString(), tester.getSize(lane).height);
    final corner = find.byKey(ValueKey<String>('atl-fade-in-${clip.id}'));
    final wasTop = rampTop();
    final wasCorner = tester.getCenter(corner).dy;

    final line = find.byKey(ValueKey<String>('atl-gain-${clip.id}'));
    expect(line, findsOneWidget, reason: 'every clip wears its own gain line');
    const write = 'layer_reference_set_clip_gain';
    calls
      ..reset()
      ..counting = true;
    final gesture = await tester.startGesture(tester.getCenter(line));
    await tester.pump();
    for (var i = 0; i < 4; i++) {
      await gesture.moveBy(const Offset(0, 6));
      await tester.pump();
    }
    expect(calls.byName[write] ?? 0, 0,
        reason: 'a pointer move wrote the gain, so a drag is as many undo '
            'steps as it has pixels:\n${calls.ranking()}');
    expect(find.byKey(ValueKey<String>('atl-gain-readout-${clip.id}')),
        findsOneWidget,
        reason: 'the level shows beside the line while it is dragged');

    await gesture.up();
    await settleFrb(tester, minRounds: 3);
    calls.counting = false;
    expect(calls.byName[write] ?? 0, 1,
        reason: 'the drag is staged in Dart and written once, on release:\n'
            '${calls.ranking()}');
    expect(p.top.getClips().single.gainDb, lessThan(0),
        reason: 'the line was pulled down and the clip is no quieter');
    expect(rampTop(), greaterThan(wasTop),
        reason: 'the ramp still rises to the top of the box rather than to '
            "the clip's own gain line");
    expect(tester.getCenter(corner).dy, greaterThan(wasCorner),
        reason: 'and the corner handle came down on to the line with it');

    // The line takes every press that lands on it, so the clip's own menu has
    // to be reachable through it.
    final menu = await tester.startGesture(tester.getCenter(line),
        kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await menu.up();
    await tester.pumpAndSettle();
    expect(find.byKey(ValueKey<String>('atl-clip-split-${clip.id}')),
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

    await tester.tapAt(onBody(tester, clip));
    await settleFrb(tester, minRounds: 3);

    expect(p.top.getClips().length, 2,
        reason: 'a razor click on a track makes an edit point, not two layers');
  });

  testWidgets('footage dropped on a track becomes a clip on it',
      (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    final box =
        tester.getRect(find.byKey(ValueKey<String>('atl-clip-${clip.id}')));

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

  testWidgets(
      'a drag that crosses a track moves the clip there, beside a '
      'marquee started on empty ground', (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    final box =
        tester.getRect(find.byKey(ValueKey<String>('atl-clip-${clip.id}')));
    // The marquee is under the lanes and takes empty ground; a clip's own
    // pointer must still be the clip's.
    await tester.dragFrom(
        Offset(box.right + 40, box.center.dy), const Offset(80, 20));
    await tester.pump();

    final other = p.bottom.getClips().single;
    final target =
        tester.getRect(find.byKey(ValueKey<String>('atl-clip-${other.id}')));
    final from = onBody(tester, clip);
    final gesture = await tester.startGesture(from);
    await tester.pump();
    await gesture.moveBy(Offset(0, target.center.dy - from.dy));
    await tester.pump();
    await gesture.up();
    await settleFrb(tester, minRounds: 4);

    expect(p.top.getClips(), isEmpty);
    expect(p.ui.cutClip.value, (layer: p.bottom, clip: clip.id));
    expect(p.ui.model.layers.length, 2,
        reason: 'moving the last clip keeps its layer and its mix');
    expect(p.bottom.getClips().length, 2,
        reason: 'and landed on the one below, over what was already there');
  });

  testWidgets('the clip header bypasses its stack and offers audio plugins',
      (tester) async {
    final p = await mountClips(tester);
    final clip = p.top.getClips().single;
    expect(clip.fx, isTrue, reason: 'a clip is heard through its stack');

    await tester.tap(find.byKey(ValueKey<String>('atl-clip-fx-${clip.id}')));
    await settleFrb(tester, minRounds: 2);
    expect(p.top.getClips().single.fx, isFalse,
        reason: "the clip's own switch bypasses the clip's own stack");
    expect(fillAlpha(tester, clip), closeTo(clipFillAlpha, 0.001),
        reason: 'pressing a control is not also picking the clip under it');

    await tester
        .tap(find.byKey(ValueKey<String>('atl-clip-add-effect-${clip.id}')));
    await tester.pump();
    expect(lumitPopupOpen, isTrue,
        reason: 'the add-effect menu drops from the button');
    final sound = listEffects().where((e) => e.category == 'audio').toList();
    expect(sound, isNotEmpty, reason: 'the built-in suite is in the catalogue');
    expect(listEffects().where((e) => e.category != 'audio'), isNotEmpty,
        reason: 'the filter is only worth asserting if it left something out');
    expect(find.byType(SubmenuRow), findsOneWidget);
    expect(find.byKey(const ValueKey<String>('fx-category-audio')),
        findsOneWidget);

    await tester.tap(find.byKey(const ValueKey<String>('fx-category-audio')));
    await tester.pump();
    for (final label in ['Gain', 'Parametric EQ', 'Compressor', 'Reverb']) {
      expect(find.text(label), findsOneWidget, reason: '$label is offered');
    }
    expect(find.text('Gaussian blur'), findsNothing,
        reason: 'and nothing that draws pixels is');
    closeLumitPopups();
    await tester.pump();
  });

  testWidgets('with both timelines up, Delete reaches the one holding the keys',
      (tester) async {
    final p = await mountClips(tester, beside: const TimelinePanelFrb());
    final clip = p.top.getClips().single;
    await tester.tapAt(onBody(tester, clip));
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
      final lanesBefore = paints(tester, 'atl-lane-blocks');
      final outlineBefore = paints(tester, 'atl-outline-blocks');

      rebuilds
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
      rebuilds
        ..counting = false
        ..remove();

      expect(paints(tester, 'atl-lane-blocks'), lanesBefore,
          reason: 'a lane block re-recorded with nothing happening to it');
      expect(paints(tester, 'atl-outline-blocks'), outlineBefore,
          reason: 'an outline block re-recorded with nothing happening to it');
      expect(rebuilds.total, 0,
          reason: 'something rebuilt itself at rest - a polling listener, or a '
              'ticker nobody stopped:\n${rebuilds.ranking()}');
    });

    testWidgets('a scrub repaints the playhead and not the lanes',
        (tester) async {
      final p = await mount(tester);
      // Twirled open, so the lanes carry rows and not only the tracks' own.
      await tester.tap(find.byKey(ValueKey<String>('atl-twirl-${p.music}')));
      await settleFrb(tester, minRounds: 2);
      // This one counts paints, and the framework refuses to end a test with a
      // foundation debug flag still set.
      rebuilds.remove();

      final lanesBefore = paints(tester, 'atl-lane-blocks');
      final headBefore = paints(tester, 'tl-playhead-layer');
      for (var frame = 1; frame <= 20; frame++) {
        p.ui.playheadFrame.value = frame;
        await tester.pump(const Duration(milliseconds: 16));
      }

      expect(paints(tester, 'atl-lane-blocks'), lanesBefore,
          reason: 'the lanes were redrawn for a playhead that moved over them');
      expect(paints(tester, 'tl-playhead-layer'), greaterThan(headBefore),
          reason: 'the playhead did not redraw, so nothing was measured');
    });

    testWidgets('a clip drag writes once, on release', (tester) async {
      rebuilds.remove();
      final p = await mountClips(tester);
      final before = p.top.getClips().single;

      final gesture = await tester.startGesture(onBody(tester, before));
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

/// A real, probeable WAV: half a second of 8 kHz mono square wave. Written
/// synchronously - an awaited async `dart:io` call in a `testWidgets` body
/// hangs the test outright.
String _toneWavFile() {
  final dir = Directory.systemTemp.createTempSync('lumit-audio-timeline');
  final file = File('${dir.path}/tone.wav');
  const rate = 8000;
  const samples = 4000;
  const dataBytes = samples * 2;
  final out = BytesBuilder();
  void ascii(String s) => out.add(s.codeUnits);
  void u16(int v) => out.add([v & 0xff, (v >> 8) & 0xff]);
  void u32(int v) =>
      out.add([v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff, (v >> 24) & 0xff]);
  ascii('RIFF');
  u32(36 + dataBytes);
  ascii('WAVE');
  ascii('fmt ');
  u32(16);
  u16(1);
  u16(1);
  u32(rate);
  u32(rate * 2);
  u16(2);
  u16(16);
  ascii('data');
  u32(dataBytes);
  final data = Uint8List(dataBytes);
  for (var i = 0; i < samples; i++) {
    final v = (i ~/ 9).isEven ? 12000 : -12000;
    data[i * 2] = v & 0xff;
    data[i * 2 + 1] = (v >> 8) & 0xff;
  }
  out.add(data);
  file.writeAsBytesSync(out.toBytes());
  return file.path;
}
