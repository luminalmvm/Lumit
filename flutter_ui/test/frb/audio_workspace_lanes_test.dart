import 'dart:io';
import 'package:lumit_flutter/src/rust/api/footage/analysis.dart';
import 'dart:typed_data';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/panels_frb.dart';
import 'package:lumit_flutter/panels/graph_channels.dart' show graphChannels;
import 'package:lumit_flutter/panels/graph_edits.dart' show commitChannelEdits;
import 'package:lumit_flutter/panels/timeline_source_wave.dart';
import 'package:lumit_flutter/panels/volume_band_frb.dart';
import 'package:lumit_flutter/panels/spectral_lane_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/routes.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/comp_time.dart' show writeMarkers;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';
import 'test_signal.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';

void main() {
  setUpAll(initEngineForTests);
  setUpAll(initTestSignals);
  tearDownAll(removeTestSignals);

  test(
      'a replaced source at the same path cannot reuse or publish the earlier sound',
      () async {
    final session = freshProject();
    final tone = File(toneWavFile());
    final media = session.state.project!.importFootage(path: tone.path);
    final (original, key, handle) = await media.timelineSource();
    expect(original, BridgeAnalysisStatus.ready);
    final signal = await handle!.waveformPage(
        page: 0, samples: false, streams: const [], multiwave: false, background: false);
    expect(signal.$1, BridgeAnalysisStatus.ready);
    expect(signal.$2!.values.any((x) => x.abs() > .1), isTrue);
    final (_, frequency, _) = await handle.waveformPage(
        page: 0, samples: false, streams: const [], multiwave: true, background: false);
    expect(frequency!.bands, 3);
    final planes = frequency.channels * frequency.bands;
    final (_, count, bytes) = await handle.cachedWaveformRun(
        page: 0, pages: 1, streams: const [], multiwave: true, background: false);
    expect(count, 1);
    expect(ByteData.sublistView(bytes).getUint32(0, Endian.little), planes);
    final (_, index) = await handle.openWaveformSource(
        first: 0, last: 0, streams: const [], multiwave: true);
    for (final cells in [1, 32, frequency.buckets]) {
      final columns = index!.source.columns(
          samples: Float64List.fromList([0, cells * 64.0]));
      expect(columns.length, 3 * planes);
      for (var c = 0; c < planes; c++) {
        var low = double.infinity, high = double.negativeInfinity, energy = 0.0;
        for (var i = 0; i < cells; i++) {
          final at = (c * frequency.buckets + i) * 3;
          low = math.min(low, frequency.values[at]);
          high = math.max(high, frequency.values[at + 1]);
          final rms = frequency.values[at + 2];
          energy += rms * rms;
        }
        expect(columns[c * 3], closeTo(low, .0001));
        expect(columns[c * 3 + 1], closeTo(high, .0001));
        expect(columns[c * 3 + 2], closeTo(math.sqrt(energy / cells), .0001));
      }
    }
    final data = tone.readAsBytesSync();
    data.fillRange(44, data.length, 0);
    final modified = tone.lastModifiedSync();
    tone.writeAsBytesSync(data, flush: true);
    tone.setLastModifiedSync(modified.add(const Duration(seconds: 3)));
    final late = await handle.waveformPage(
        page: 0, samples: false, streams: const [], multiwave: false, background: false);
    expect(late.$1, BridgeAnalysisStatus.retired);
    expect(late.$2, isNull);
    final (updated, version, next) = await media.timelineSource();
    expect(updated, BridgeAnalysisStatus.ready);
    expect(version, isNot(key));
    final quiet = await next!.waveformPage(
        page: 0, samples: false, streams: const [], multiwave: false, background: false);
    expect(quiet.$1, BridgeAnalysisStatus.ready);
    expect(quiet.$2!.values.every((x) => x == 0), isTrue);
    next.retire();
    final stopped = await next.cachedWaveformRun(
        page: 0, pages: 1, streams: const [], multiwave: false, background: true);
    expect(stopped.$1, BridgeAnalysisStatus.retired);
  });

  testWidgets(
      'Audio uses the NLE timeline and updates the Master after a gain edit',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Mix');
    p.uiState.setSelectedComp(comp);
    final music = p.state.project!.importFootage(path: toneWavFile());
    comp.addFootageLayer(footage: music);
    final layer = comp.getLayers().single;
    final clip = layer.getClips().single;
    final picture = comp.addSolidLayer();
    final bus = comp.addBusLayer();
    layer.setAudioRoutes(sends: [
      BridgeSend(
          bus: bus.internallayerId,
          level: const BridgeScalar.static_(-12),
          pre: false),
    ]);
    p.uiState.model.refresh();
    p.uiState.workspace.applyWorkspacePreset(WorkspacePreset.audio);
    p.uiState.activePane.value = Panel.audioTimeline.pane();

    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: Builder(
        builder: (context) =>
            buildPanelBodyFrb(context, Panel.audioTimeline.pane()),
      ),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 600),
    ));
    final master = find.byKey(const ValueKey('atl-master-waveform'));
    SourceWavePainter? painter() => tester
        .widgetList<CustomPaint>(
            find.descendant(of: master, matching: find.byType(CustomPaint)))
        .map((paint) => paint.painter)
        .whereType<SourceWavePainter>()
        .firstOrNull;
    final samples = Float64List.fromList([4800, 9600]);
    double? busEnergy() {
      final lane = find.byKey(ValueKey('ctl-lane-${bus.internallayerId}'));
      final paint =
          tester.widget<CustomPaint>(lane).painter! as CutTrackPainter;
      return paint.busWave?.value?.call(samples).last;
    }

    double energy() =>
        painter()?.columns?.value?.call(samples).last ?? double.nan;
    Future<void> waitForWave(bool Function() ready) async {
      for (var turn = 0; turn < 600 && !ready(); turn++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 25)));
        await tester.pump(const Duration(milliseconds: 25));
      }
    }

    await waitForWave(() => energy() > 0 && (busEnergy() ?? 0) > 0);
    expect(busEnergy(), greaterThan(0));
    final before = energy();
    expect(before, greaterThan(0));
    final soundLane = find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));
    expect(soundLane, findsOneWidget);
    expect(find.byKey(ValueKey('ctl-lane-${picture.internallayerId}')),
        findsNothing);
    final height = tester.getSize(soundLane).height;
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendEventToBinding(PointerScrollEvent(
      position: tester.getCenter(soundLane),
      scrollDelta: const Offset(0, -180),
    ));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pump();
    expect(tester.getSize(soundLane).height, greaterThan(height));

    layer.setClipGain(clip: clip.id, db: -18);
    p.uiState.model.refresh();
    await tester.pump();
    expect(energy(), closeTo(before, 0.0001));
    await waitForWave(() => energy() < before * 0.5);
    expect(energy(), allOf(greaterThan(0), lessThan(before * 0.5)));
    expect(painter()?.reveal?.value, 1);
    expect(comp.soundMix(), isFalse);

    Future<void> trackMenu(String key) async {
      final at = tester.getTopLeft(soundLane);
      await tester.tapAt(Offset(114, at.dy + 10),
          kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('ctl-head-record')), findsOneWidget);
      final item = find.byKey(ValueKey(key));
      await tester.ensureVisible(item);
      await tester.tap(item);
      await tester.pump();
      await settleFrb(tester);
    }

    await trackMenu('ctl-head-spectrogram');
    await waitForWave(() => tester
        .widgetList<SpectralLane>(find.byType(SpectralLane))
        .any((lane) => (lane.grid?.values.any((bin) => bin > 0) ?? false)));
    expect(
        tester
            .widgetList<SpectralLane>(find.byType(SpectralLane))
            .any((lane) => lane.grid?.values.any((bin) => bin > 0) ?? false),
        isTrue);
    await trackMenu('ctl-head-send-automation');
    final sendLane = find.byKey(ValueKey(
        'ctl-send-lane-${layer.internallayerId}/sends/${bus.internallayerId}'));
    expect(sendLane, findsOneWidget);
    final curve = find
        .descendant(
          of: sendLane,
          matching: find.byWidgetPredicate((widget) =>
              widget is CustomPaint && widget.painter is VolumeBandPainter),
        )
        .first;
    final band =
        tester.widget<CustomPaint>(curve).painter! as VolumeBandPainter;
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.tapAt(
      tester.getTopLeft(curve) +
          Offset((band.from + band.to) / 2, band.curve.first.dy),
      kind: PointerDeviceKind.mouse,
    );
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    expect(layer.getInfo().sends.single.level, isA<BridgeScalar_Keyframed>());

    final paint =
        tester.widget<CustomPaint>(curve).painter! as VolumeBandPainter;
    final axis = tester
        .widget<VolumeBand>(find.descendant(
          of: sendLane,
          matching: find.byType(VolumeBand),
        ))
        .axis;
    final initial = paint.points.single;
    final target = axis.frameAt(initial.dx + 25);
    writeMarkers(comp, [
      BridgeMarker(
          id: const Uuid().v4obj(),
          time: comp.timeOfFrame(frame: target),
          label: 'Send',
          isBeat: false),
    ]);
    p.uiState.model.refresh();
    await settleFrb(tester);
    final origin = tester.getTopLeft(curve);
    final mouse = await tester.startGesture(origin + initial,
        kind: PointerDeviceKind.mouse);
    await mouse.moveTo(origin + initial + const Offset(5, 0));
    await tester.pump();
    await mouse.moveTo(origin + Offset(axis.xOf(target) - 4, initial.dy));
    await tester.pump();
    await mouse.moveTo(origin + Offset(axis.xOf(target) + 5, initial.dy));
    await tester.pump();
    final latched =
        tester.widget<CustomPaint>(curve).painter! as VolumeBandPainter;
    expect(latched.snapX, closeTo(axis.xOf(target), 0.001));
    await mouse.up();
    await settleFrb(tester);
    final level = layer.getInfo().sends.single.level as BridgeScalar_Keyframed;
    expect(comp.frameAtTime(time: level.field0.single.time), target);

    p.uiState.model.refresh();
    final id = layer.internallayerId;
    final curves = graphChannels(
        scope: p.uiState.propertyScope,
        layers: p.uiState.model.layers,
        selected: ['$id/sends/${bus.internallayerId}', '$id/audio/pan']);
    expect(curves.length, 2);
    expect(curves.first.keys.single.time, level.field0.single.time);
    final revision = comp.documentRevision();
    expect(commitChannelEdits({
      curves.first: const BridgeScalar.static_(-18),
      curves.last: const BridgeScalar.static_(.25),
    }), isTrue);
    expect(comp.documentRevision(), revision + 1);
    expect(layer.getInfo().sends.single.level, const BridgeScalar.static_(-18));
    expect(layer.getInfo().pan, const BridgeScalar.static_(.25));
    expect(commitChannelEdits({curves.first: level}), isFalse);
    p.state.project!.undo();
    p.uiState.model.refresh();
    expect(layer.getInfo().sends.single.level, level);
    expect(layer.getInfo().pan, const BridgeScalar.static_(0));
    await settleFrb(tester);

    final mute = find.byKey(ValueKey('ctl-audible-${layer.internallayerId}'));
    await tester.tap(mute);
    await tester.pump();
    await waitForWave(() => energy() == 0 && busEnergy() == 0);
    expect(busEnergy(), 0);
    final busAfterMute = await tester.runAsync(() => comp.audioMixPeaks(
          startSeconds: 0,
          endSeconds: 0.5,
          buckets: 32,
          bus: bus.internallayerId,
        ));
    expect(busAfterMute!.buckets, 32);
    expect(busAfterMute.values.every((peak) => peak == 0), isTrue);
    await waitForWave(() => energy() == 0);
    expect(painter()?.columns?.value, isNotNull);
    expect(energy(), 0);
    await settleFrb(tester);
    await tester.pumpWidget(const SizedBox.shrink());
  });
}
