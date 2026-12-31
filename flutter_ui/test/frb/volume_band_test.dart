
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/volume_band_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a Volume with an expression shows it, and taking it off holds',
      (tester) async {
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform, (call) async => null);
    addTearDown(() => tester.binding.defaultBinaryMessenger
        .setMockMethodCallHandler(SystemChannels.platform, null));
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Cut');
    p.uiState.setSelectedComp(comp);
    final music = p.state.project!.importFootage(path: _toneWavFile());
    comp.addFootageLayer(footage: music);
    final layer = comp.getLayers().first;
    layer.setVolumeDb(
        value: const BridgeScalar.expression(
            'transform.opacity / -10', BridgeExpressionLanguage.javaScript));
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 600),
    ));
    await tester.pump();
    await settleFrb(tester, minRounds: 8);
    await tester.tap(
        find.byKey(ValueKey<String>('tl-twirl-${layer.internallayerId}')));
    await settleFrb(tester,
        until: () => find.text('Audio').evaluate().isNotEmpty);
    await tester.tap(find.text('Audio'));
    await tester.pump();

    expect(find.byType(EffectParamRowExpression), findsOneWidget);
    await tester.tap(find.text('Volume'), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Remove expression'));
    await tester.pumpAndSettle();
    expect(layer.getVolumeDb(), const BridgeScalar.static_(-10));
  });

  testWidgets('a key below the band stays put when its line is dragged',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Cut');
    p.uiState.setSelectedComp(comp);
    final path = _toneWavFile();
    final music = p.state.project!.importFootage(path: '$path.offline.mov');
    comp.addFootageLayer(footage: music);
    music.relink(path: path);
    final layer = comp.getLayers().first;
    layer.setSpan(
        span: const BridgeSpan(
      inPoint: BridgeRational(num: 0, den: 1),
      outPoint: BridgeRational(num: 5, den: 1),
      startOffset: BridgeRational(num: 0, den: 1),
    ));
    BridgeKeyframe key(int second, double value) => BridgeKeyframe(
        time: BridgeRational(num: second, den: 1),
        value: value,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear());
    layer.setVolumeDb(value: BridgeScalar.keyframed([key(1, 0), key(4, -80)]));
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 600),
    ));
    await tester.pump();
    await settleFrb(tester, minRounds: 8);
    final id = layer.internallayerId;
    await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
    await settleFrb(tester,
        until: () => find.text('Audio').evaluate().isNotEmpty);
    await tester.tap(find.text('Audio'));
    await tester.pump();
    await tester.tap(find.text('Waveform'));
    await tester.pump();
    final band = find.byKey(ValueKey<String>('tl-volume-band-$id'));
    final at = tester.getRect(band).topLeft;
    List<Offset> points() => (tester
            .widget<CustomPaint>(find.descendant(
                of: band, matching: find.byType(CustomPaint)))
            .painter! as VolumeBandPainter)
        .points;
    final middle = Offset.lerp(points().first, points().last, 0.5)!;
    final press = await tester.startGesture(at + middle,
        kind: PointerDeviceKind.mouse);
    await tester.pump(const Duration(milliseconds: 60));
    for (var i = 0; i < 6; i++) {
      await press.moveBy(const Offset(0, 3));
      await tester.pump();
    }
    await press.up();
    await tester.pump();
    final keys = (layer.getVolumeDb() as BridgeScalar_Keyframed).field0;
    expect(keys.first.value, lessThan(-1));
    expect(keys.last.value, -80);

    final again = await tester.startGesture(at + points().first,
        kind: PointerDeviceKind.mouse);
    await again.moveBy(const Offset(0, -10));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await again.up();
    await tester.pump();
    expect(layer.getVolumeDb(), BridgeScalar.keyframed(keys));
  });

  testWidgets('the rubber band writes volume keyframes and drags their level',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Cut');
    p.uiState.setSelectedComp(comp);
    final path = _toneWavFile();
    final music = p.state.project!.importFootage(path: '$path.offline.mov');
    comp.addFootageLayer(footage: music);
    music.relink(path: path);
    p.uiState.model.refresh();

    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 600),
    ));
    await tester.pump();
    // The audio probe is a real trip into FFmpeg; the Audio group appears
    // once it answers.
    await settleFrb(tester, minRounds: 8);

    final layer = comp.getLayers().first;
    final id = layer.internallayerId;

    await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
    await settleFrb(tester,
        until: () => find.text('Audio').evaluate().isNotEmpty);
    await tester.tap(find.text('Audio'));
    await tester.pump();
    await tester.tap(find.text('Waveform'));
    await tester.pump();

    final band = find.byKey(ValueKey<String>('tl-volume-band-$id'));
    expect(band, findsOneWidget, reason: 'the band rides the waveform lane');

    final rect = tester.getRect(band);
    const span = volumeBandTopDb - volumeBandFloorDb;
    double yOf(double db) =>
        rect.top + 1 + (volumeBandTopDb - db) / span * (rect.height - 2);
    final ends = (tester
            .widget<CustomPaint>(find.descendant(
                of: band, matching: find.byType(CustomPaint)))
            .painter! as VolumeBandPainter)
        .points;
    double xAt(double f) =>
        rect.left + ends.first.dx + (ends.last.dx - ends.first.dx) * f;

    BridgeScalar volume() => p.uiState.model.heldLayers
        .firstWhere((e) => e.layer.internallayerId == id)
        .info
        .volumeDb;

    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.tapAt(Offset(xAt(0.3), yOf(0)));
    await tester.pump();
    expect((volume() as BridgeScalar_Keyframed).field0, hasLength(1),
        reason: 'the first click planted');
    await tester.pump();
    await tester.tapAt(Offset(xAt(0.6), yOf(0)));
    await tester.pump();
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    var keys = (volume() as BridgeScalar_Keyframed).field0;
    expect(keys, hasLength(2), reason: 'two planted keys');
    expect(keys[0].value, closeTo(0, 0.5),
        reason: 'a planted key takes the level the line already read');

    final gesture = await tester.startGesture(
      Offset(xAt(0.6), yOf(keys[1].value)),
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump(const Duration(milliseconds: 60));
    for (var i = 0; i < 12; i++) {
      await gesture.moveBy(const Offset(0, 4));
      await tester.pump();
    }
    await gesture.up();
    await tester.pump();
    keys = (volume() as BridgeScalar_Keyframed).field0;
    expect(keys[1].value, lessThan(-10),
        reason: 'a real travel is a real drop at the band scale');
    expect(keys[0].value, closeTo(0, 0.5), reason: 'the other key held still');

    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await tester.tapAt(Offset(xAt(0.3), yOf(keys[0].value)));
    await tester.pump();
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    keys = (volume() as BridgeScalar_Keyframed).field0;
    expect(keys, hasLength(1), reason: 'the clicked key went');

    layer.setVolumeDb(
        value: BridgeScalar.keyframed([
      BridgeKeyframe(
        time: keys.single.time,
        value: -100,
        interpIn: keys.single.interpIn,
        interpOut: keys.single.interpOut,
      ),
    ]));
    p.uiState.model.refresh();
    await tester.pump();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    final along = await tester.startGesture(Offset(xAt(0.6), yOf(volumeBandFloorDb)),
        kind: PointerDeviceKind.mouse);
    await tester.pump(const Duration(milliseconds: 60));
    for (var i = 0; i < 6; i++) {
      await along.moveBy(const Offset(-10, 0));
      await tester.pump();
    }
    await along.up();
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pump();
    final moved = (volume() as BridgeScalar_Keyframed).field0.single;
    expect(moved.time, isNot(keys.single.time));
    expect(moved.value, -100);
  });
}

/// A real, probeable WAV: half a second of 8 kHz mono square wave. Written
/// synchronously — an awaited async `dart:io` call in a `testWidgets` body
/// hangs the test outright.
String _toneWavFile() {
  final dir = Directory.systemTemp.createTempSync('lumit-band');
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
