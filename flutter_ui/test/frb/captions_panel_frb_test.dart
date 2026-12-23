import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/caption_styles.dart';
import 'package:lumit_flutter/panels/captions_panel_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/state/dock.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Captions', () {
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
      await tester.enterText(find.byKey(const ValueKey('captions-find')), 'cat');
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

      await tester.tap(
          find.byKey(ValueKey<int>(layer.captions()!.cues.last.index)));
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

      cutSelectionFrb(p.state, p.uiState);
      expect(comp.getLayers(), hasLength(1));
    });
  }, skip: !engineAvailable);
}
