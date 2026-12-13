import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  /// A comp with a picture layer and a layer that is nothing but sound, which
  /// is the only kind the fold takes.
  Future<
      ({
        LumitState state,
        LumitUiState ui,
        CompositionReference comp,
        String music
      })> mount(WidgetTester tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Cut');
    p.uiState.setSelectedComp(comp);
    comp.addSolidLayer();
    final wav = p.state.project!.importFootage(path: _toneWavFile());
    comp.addFootageLayer(footage: wav, asSequence: false);
    final music = [
      for (final layer in comp.getLayers())
        if (layer.getKind() == BridgeLayerKind.audio)
          layer.internallayerId.toString(),
    ].single;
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
    // The audio probe is a real trip into FFmpeg.
    await settleFrb(tester, minRounds: 8);
    return (state: p.state, ui: p.uiState, comp: comp, music: music);
  }

  final row = find.byKey(const ValueKey('tl-sound-mix-row'));

  Future<void> mix(
      WidgetTester tester,
      ({
        LumitState state,
        LumitUiState ui,
        CompositionReference comp,
        String music
      }) p) async {
    p.comp.setSoundMix(mixed: true);
    p.ui.model.refresh();
    await settleFrb(tester, minRounds: 2);
  }

  testWidgets('a saved mix mark keeps audio layers visible in Edit', (tester) async {
    final p = await mount(tester);
    final music = find.byKey(ValueKey<String>('tl-rowbody-${p.music}'));
    expect(music, findsOneWidget);

    await mix(tester, p);

    expect(music, findsOneWidget);
    expect(row, findsNothing);
    expect(p.comp.getLayers(), hasLength(2));
  });
}

/// A real, probeable WAV: half a second of 8 kHz mono square wave. Written
/// synchronously - an awaited async `dart:io` call in a `testWidgets` body
/// hangs the test outright.
String _toneWavFile() {
  final dir = Directory.systemTemp.createTempSync('lumit-sound-mix');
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
