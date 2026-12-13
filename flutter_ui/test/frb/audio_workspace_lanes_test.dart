import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/panels_frb.dart';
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

void main() {
  setUpAll(initEngineForTests);

  testWidgets(
      'Audio uses the NLE timeline and updates the Master after a gain edit',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Mix');
    p.uiState.setSelectedComp(comp);
    final music = p.state.project!.importFootage(path: _toneWavFile());
    comp.addFootageLayer(footage: music, asSequence: false);
    final layer = comp.getLayers().single;
    layer.convertToSequenced();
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
    double energy() => painter()?.columns?.value?.call(samples).last ?? 0;
    Future<void> waitForWave(bool Function() ready) async {
      for (var turn = 0; turn < 100 && !ready(); turn++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 25)));
        await tester.pump(const Duration(milliseconds: 25));
      }
    }

    await waitForWave(() => energy() > 0);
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
    final curve = find.descendant(
      of: sendLane,
      matching: find.byWidgetPredicate((widget) =>
          widget is CustomPaint && widget.painter is VolumeBandPainter),
    ).first;
    final band = tester.widget<CustomPaint>(curve).painter! as VolumeBandPainter;
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.tapAt(
      tester.getTopLeft(curve) + Offset((band.from + band.to) / 2, band.curve.first.dy),
      kind: PointerDeviceKind.mouse,
    );
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    expect(layer.getInfo().sends.single.level, isA<BridgeScalar_Keyframed>());

    final paint = tester.widget<CustomPaint>(curve).painter! as VolumeBandPainter;
    final axis = tester.widget<VolumeBand>(find.descendant(
      of: sendLane, matching: find.byType(VolumeBand),
    )).axis;
    final initial = paint.points.single;
    final target = axis.frameAt(initial.dx + 25);
    writeMarkers(comp, [
      BridgeMarker(id: const Uuid().v4obj(), time: comp.timeOfFrame(frame: target),
          label: 'Send', isBeat: false),
    ]);
    p.uiState.model.refresh();
    await settleFrb(tester);
    final origin = tester.getTopLeft(curve);
    final mouse = await tester.startGesture(origin + initial, kind: PointerDeviceKind.mouse);
    await mouse.moveTo(origin + initial + const Offset(5, 0));
    await tester.pump();
    await mouse.moveTo(origin + Offset(axis.xOf(target) - 4, initial.dy));
    await tester.pump();
    await mouse.moveTo(origin + Offset(axis.xOf(target) + 5, initial.dy));
    await tester.pump();
    final latched = tester.widget<CustomPaint>(curve).painter! as VolumeBandPainter;
    expect(latched.snapX, closeTo(axis.xOf(target), 0.001));
    await mouse.up();
    await settleFrb(tester);
    final level = layer.getInfo().sends.single.level as BridgeScalar_Keyframed;
    expect(comp.frameAtTime(time: level.field0.single.time), target);

    final mute = find.byKey(ValueKey('ctl-audible-${layer.internallayerId}'));
    await tester.tap(mute);
    await tester.pump();
    final busAfterMute = await tester.runAsync(() => comp.audioMixPeaks(
          startSeconds: 0,
          endSeconds: 0.5,
          buckets: 32,
          bus: bus.internallayerId,
        ));
    expect(busAfterMute!.values.every((peak) => peak == 0), isTrue);
    await waitForWave(() => energy() == 0);
    expect(painter()?.columns?.value, isNotNull);
    expect(energy(), 0);
    await settleFrb(tester);
    await tester.pumpWidget(const SizedBox.shrink());
  });
}

/// A real, probeable WAV: half a second of 8 kHz mono square wave. Written
/// synchronously — an awaited async `dart:io` call in a `testWidgets` body
/// hangs the test outright.
String _toneWavFile() {
  final dir = Directory.systemTemp.createTempSync('lumit-lanes');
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
