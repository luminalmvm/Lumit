import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_outline_row_frb.dart'
    show RowRenameField;
import 'package:lumit_flutter/panels/viewer_panel_frb.dart' show SourceBar;
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeRational;
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/viewer_views.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  for (final preset in [BridgeKeymapPreset.lumit, BridgeKeymapPreset.vegas]) {
    testWidgets('Enter while playing, $preset', (tester) async {
      tester.view.physicalSize = const Size(1800, 1100);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      final ui = p.uiState;
      final comp = p.state.project!.newComposition(name: 'Scene');
      ui.setSelectedComp(comp);
      final layer = comp.addNullLayer();
      await tester.pumpWidget(hostPanel(
          child: const LumitAppView(), state: p.state, uiState: ui));
      await tester.pump();
      ui.model.refresh();
      ui.setSelection([layer]);
      ui.frontPanel(Panel.timeline);
      await tester.pump();
      await tester.runAsync(() => ui.keymap.loadPreset(preset));
      addTearDown(() => ui.keymap.loadPreset(BridgeKeymapPreset.lumit));
      final stops = preset == BridgeKeymapPreset.vegas;
      final renaming = find.byType(RowRenameField);

      void playFrom5To20() {
        ui.playheadFrame.value = 5;
        ui.play();
        ui.playheadFrame.value = 20;
      }

      playFrom5To20();
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
      expect(ui.playing.value, isFalse);
      expect(ui.playheadFrame.value, 5);

      playFrom5To20();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.enter);
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.enter);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(ui.playing.value, !stops);
      expect(ui.playheadFrame.value, 20);
      expect(renaming, stops ? findsNothing : findsOneWidget);

      if (stops) {
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.pump();
        expect(renaming, findsOneWidget);
      }
      if (ui.playing.value) ui.stopPlayback();
      await tester.pump(const Duration(seconds: 1));
    });
  }

  testWidgets('closing the source view that plays leaves the other its keys',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    const facts = BridgeMediaInfo(
      width: 16,
      height: 16,
      fpsNum: 30,
      fpsDen: 1,
      duration: BridgeRational(num: 10, den: 1),
      videoCodec: 'h264',
      channels: 0,
      sampleRate: 0,
      audioStreams: 0,
      isStill: false,
      startFrame: 0,
      startDropFrame: false,
    );
    final views = [
      for (var i = 0; i < 2; i++)
        ViewerSurface(id: 'view-$i', engineId: 50 + i, mode: ViewMode.footage),
    ];
    final shown = ValueNotifier(views);
    addTearDown(shown.dispose);
    await tester.pumpWidget(hostPanel(
      size: const Size(800, 600),
      child: ValueListenableBuilder(
        valueListenable: shown,
        builder: (_, views, __) => Column(children: [
          for (final view in views)
            SourceBar(key: ValueKey(view.id), view: view, facts: facts),
        ]),
      ),
      state: p.state,
      uiState: ui,
    ));

    await tester.tap(find.descendant(
        of: find.byKey(const ValueKey('view-0')),
        matching: find.byKey(const ValueKey('source-play'))));
    expect(ui.sourcePlaying.value, isTrue);

    shown.value = [views.last];
    await tester.pump();
    expect(ui.sourcePlaying.value, isFalse);
    expect(ui.driveSource(views.last, 'playback.toggle'), isTrue);
    expect(ui.sourcePlaying.value, isTrue);
    ui.sourceStop!();
    expect(ui.sourcePlaying.value, isFalse);
    await tester.pump(const Duration(seconds: 1));
  });
}
