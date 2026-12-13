// The Roto brush's seam: strokes down, the status up, and the words a refusal
// is shown in (docs/08 §3.96).
//
// Every document operation here is genuine; see frb_test_support.dart. What is
// *not* genuine is a propagated matte, and it cannot be: a matte is the answer
// to a minute of decoding and solving a real media file, and driving one is
// `lumit-render`'s own job (docs/impl/roto.md §5). What the *engine* does with a
// run is asserted in Rust. What is asserted here is what this side does: carry a
// scribble into the document as one undoable edit, read it back, and have words
// for every reason the engine can refuse with.

import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/roto.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/tools.dart';

import 'frb_test_support.dart';
import 'test_signal.dart';

void main() {
  setUpAll(initEngineForTests);
  setUpAll(initTestSignals);
  tearDownAll(removeTestSignals);

  group('Roto brush (frb)', () {
    testWidgets('a Cut stroke belongs to the selected footage clip and its source frame',
        (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newComposition(name: 'Programme');
      final file = File('../web/src/assets/projects/stack.mp4').absolute;
      comp.addFootageLayer(footage: project.importFootage(path: file.path), asSequence: true);
      final layer = comp.getLayers().single;
      layer.cutClipAt(frame: 40);
      final clips = layer.getClips();
      expect(clips, hasLength(2));
      final left = clips.first.id;
      final right = clips.last.id;
      comp.addFootageLayer(footage:project.importFootage(path:toneWavFile()),asSequence:true);
      final audio = comp.getLayers().firstWhere((l)=>l.getKind()==BridgeLayerKind.audio);
      final linked = audio.getClips().single.id;
      comp.cutSetLink(clips:[right,linked],linked:true);
      final ui = p.uiState;
      ui.setSelectedComp(comp, atFrame: 50);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      ui.selectTimelineClips({right.toString(), linked.toString()}, primary:right.toString());
      expect(ui.timelineClipIds.value, hasLength(2));
      expect(ui.focusedPicture?.clip, right);
      ui.tools.select(ToolMode.rotoBrush);
      await tester.pumpWidget(hostPanel(
          state: p.state, uiState: ui, child: const ViewerPanelFrb()));
      await tester.pumpAndSettle();
      final stage = find.byType(ViewerStage);
      final fitted = tester.widget<ViewerStage>(stage).fitted;
      final origin = tester.getTopLeft(stage) + fitted.center;
      final frame = layer.clipRotoSourceFrame(clip: right, frame: 50);
      final before = project.historyEntries().length;
      final drag = await tester.startGesture(origin);
      for (var i = 0; i < 5; i++) {
        await drag.moveBy(const Offset(7, 4));
        await tester.pump();
      }
      await drag.up();
      await tester.pump();
      final brush = layer.getClipEffects(clip: right, onCompClock: false).single;
      final status = layer.clipRotoStatus(clip: right, effect: brush.id());
      expect(status.baseFrame, frame);
      expect(status.strokes, 1);
      expect(layer.getClipEffects(clip: left, onCompClock: false), isEmpty);
      expect(layer.getEffects(), isEmpty);
      expect(ui.selectedComp, comp);
      expect(project.historyEntries().length, before + 1);
      await tester.pumpWidget(const SizedBox.shrink());
      project.undo();
      expect(layer.getClipEffects(clip: right, onCompClock: false), isEmpty);
    });

    ({LayerReference layer, BridgeEffectInstance brush}) withBrush() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      comp.addFootageLayer(footage: footage, asSequence: false);
      final layer = comp.getLayers().single;
      layer.addEffect(name: 'roto_brush');
      return (layer: layer, brush: layer.getEffects().single);
    }

    testWidgets('clearing takes the strokes and the base with it', (tester) async {
      final w = withBrush();
      final brush = w.brush;
      final id = brush.id();
      brush.rotoAddStroke(
        points: const [1, 1, 5, 5],
        radius: 3,
        kind: BridgeRotoStrokeKind.foreground,
        frame: 2,
      );
      brush.rotoClear();
      w.layer.setEffects(effects: [brush]);
      final status = rotoStatus(layer: w.layer, effect: id);
      expect(status.strokes, 0);
      expect(status.baseFrame, isNull);
    });
  });
}
