
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/timeline_bar_frb.dart' show footageSourceFrames;
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeRational;
import 'package:lumit_flutter/src/rust/api/footage.dart' show BridgeMediaInfo;
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeCameraPose;
import 'package:lumit_flutter/src/rust/api/model.dart' show BridgeModelDisplay;
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/ui_state.dart';
import 'package:lumit_flutter/state/viewer_view.dart' show PreviewResolution;
import 'package:lumit_flutter/state/viewer_views.dart';

void main() {
  group('the dock holds more than one Viewer', () {
    test('an arrangement written before panes had numbers reads unchanged', () {
      final old = {
        'kind': 'split',
        'axis': 'horizontal',
        'shares': [0.5, 0.5],
        'children': [
          {'kind': 'pane', 'panel': 'viewer'},
          {'kind': 'pane', 'panel': 'timeline'},
        ],
      };
      final read = DockNode.fromJson(old)! as DockSplit;
      expect(panesIn(read), [
        (panel: Panel.viewer, instance: 0),
        (panel: Panel.timeline, instance: 0),
      ]);
      // And it writes back the same bytes: instance 0 is left out, so a
      // workspace with one Viewer is untouched by any of this.
      expect(read.toJson(), old);
    });
  });

  group('views', () {
    ViewerViews viewsWith(int count) {
      final views = ViewerViews();
      views.paneLayouts[Panel.viewer.pane()] = switch (count) {
        1 => ViewLayout.one,
        2 => ViewLayout.twoAcross,
        _ => ViewLayout.four,
      };
      views.forPane(Panel.viewer.pane());
      return views;
    }

    test('a compare that split one view puts it back when it ends', () {
      final views = viewsWith(1);
      final pane = Panel.viewer.pane();
      views.setCompare(pane, CompareMode.wipe);
      expect(views.forPane(pane).length, 2);
      views.setCompare(pane, CompareMode.none);
      expect(views.layoutOf(pane), ViewLayout.one);
      expect(views.forPane(pane).length, 1);
    });

    test('choosing one view ends a compare of two', () {
      final views = viewsWith(1);
      final pane = Panel.viewer.pane();
      views.setCompare(pane, CompareMode.wipe);
      views.setLayout(pane, ViewLayout.one);
      expect(views.compareOf(pane), CompareMode.none);
      views.setCompare(pane, CompareMode.wipe);
      expect(views.forPane(pane).length, 2);
    });

    test('a pane makes the views its layout asks for, and no more', () {
      final views = viewsWith(4);
      expect(views.forPane(Panel.viewer.pane()).length, 4);
      views.forPane(Panel.viewer.pane()).first.mode = ViewMode.footage;
      views.setLayout(Panel.viewer.pane(), ViewLayout.one);
      expect(views.forPane(Panel.viewer.pane()).length, 1);
      expect(views.forPane(Panel.viewer.pane()).single.mode,
          ViewMode.composition,
          reason: 'the source side goes before the composition does');
      expect(views.views.length, 1, reason: 'the closed views are let go of');
      expect(views.takeClosed().length, 3,
          reason: 'and the engine is told, so their textures go with them');
    });

    test('a locked active view is not stolen', () {
      final views = viewsWith(2);
      final pair = views.forPane(Panel.viewer.pane());
      views.front(pair[0].id);
      pair[0].locked = true;
      expect(views.viewForOpening(Panel.viewer.pane())?.id, pair[1].id,
          reason: 'it lands in the other, unlocked view');
    });

    /// A file has no transport of its own, and the composition being played
    /// must not be painted over the clip somebody is looking at.
    test('the transport never plays into a view of a file', () {
      final views = viewsWith(2);
      final pair = views.forPane(Panel.viewer.pane());
      pair[0].mode = ViewMode.footage;
      pair[0].itemId = 'item-a';
      views.front(pair[0].id);
      expect(views.leading(null)?.id, pair[1].id,
          reason: 'the picture goes to the composition view beside it');

      pair[1].mode = ViewMode.footage;
      expect(views.leading(null)?.id, pair[0].id,
          reason: 'with nowhere better it is the active one, as before');
    });

    test('the active view leads unless another view of the comp is named', () {
      final views = viewsWith(1);
      final viewer = views.forPane(Panel.viewer.pane()).single;
      const pane = (panel: Panel.viewer, instance: 1);
      final viewport = views.forPane(pane).single;
      views.viewportPanes.add(pane);
      viewer.compId = viewport.compId = 'comp-a';
      views.front(viewport.id);
      expect(views.leading('comp-a')?.id, viewport.id);
      expect(views.leading('comp-a', shown: (v) => v == viewer)?.id, viewer.id,
          reason: 'one that is hidden gives way');
      expect(views.leading('comp-a', shown: (_) => false)?.id, viewport.id);
      views.front(viewer.id);
      expect(views.leading('comp-a')?.id, viewer.id);
      viewer.mode = ViewMode.footage;
      expect(views.leading('comp-a')?.id, viewport.id);
      viewer.mode = ViewMode.composition;
      viewer.compId = 'comp-b';
      expect(views.leading('comp-a')?.id, viewport.id);
      views.alwaysPreviewId = viewer.id;
      expect(views.leading('comp-a')?.id, viewport.id);
      viewer.compId = 'comp-a';
      expect(views.leading('comp-a')?.id, viewer.id);
      views.alwaysPreviewId = viewport.id;
      expect(views.leading('comp-a')?.id, viewport.id);
    });

    test('both halves round-trip, and each drops what the other does not name',
        () {
      final views = viewsWith(2);
      final pair = views.forPane(Panel.viewer.pane());
      pair[0].compId = 'comp-a';
      pair[1].compId = 'comp-b';
      pair[1].locked = true;
      pair[1].magnification = 2.0;
      pair[1].look = (stops: -1.25, toneMap: true);
      pair[1].region = [0.1, 0.2, 0.8, 0.9];
      views.front(pair[1].id);
      views.alwaysPreviewId = pair[0].id;
      views.setCompare(Panel.viewer.pane(), CompareMode.wipe);
      views.setDivider(Panel.viewer.pane(), 0.3);
      views.viewportPanes.add(Panel.viewer.pane());
      const free = BridgeCameraPose(
        zoom: 2000,
        x: 10,
        y: -20,
        z: -3000,
        rotationX: -15,
        rotationY: 30,
        rotationZ: 0,
      );
      pair[1].cameraPoses['comp-b/free'] = free;
      pair[1].orthoZooms['comp-b'] = 2666;
      pair[1].resolution = PreviewResolution.quarter;
      pair[1].viewDisplay = BridgeModelDisplay.normals;
      pair[1].faces = true;

      final project = views.toProjectJson();
      final workspace = views.toWorkspaceJson();

      final back = ViewerViews()..restore(project, workspace);
      final read = back.forPane(Panel.viewer.pane());
      expect(read.length, 2);
      expect(read[0].compId, 'comp-a');
      expect(read[1].compId, 'comp-b');
      expect(read[1].locked, isTrue);
      expect(read[1].magnification, 2.0);
      expect(read[1].look, (stops: -1.25, toneMap: true));
      expect(read[1].region, [0.1, 0.2, 0.8, 0.9]);
      expect(back.activeId, read[1].id);
      expect(back.alwaysPreviewId, read[0].id);
      expect(back.compareOf(Panel.viewer.pane()), CompareMode.wipe);
      expect(back.dividerOf(Panel.viewer.pane()), 0.3);
      expect(back.viewportPanes, {Panel.viewer.pane()});
      expect(read[1].cameraPoses['comp-b/free'], free);
      expect(read[1].orthoZooms, {'comp-b': 2666.0});
      expect(read[1].resolution, PreviewResolution.quarter);
      expect(read[1].viewDisplay, BridgeModelDisplay.normals);
      expect(read[1].cameraDisplay, isNull);
      expect(read[1].faces, isTrue);

      // **A workspace someone sent you carries no locks.** The project half
      // is what says what a view shows; without it the views are laid out and
      // bound to nothing.
      final shared = ViewerViews()..restore(null, workspace);
      expect(shared.views, isEmpty,
          reason: 'a view the project does not describe is not restored');

      final orphaned = ViewerViews()..restore(project, null);
      expect(orphaned.views, isEmpty);
    });

    test('a malformed record opens as a default rather than failing', () {
      final views = ViewerViews()
        ..restore(
          [
            {'id': 'a', 'zoom': 'not a number', 'region': [1, 2]},
            {'no id': true},
            'not a map',
          ],
          {
            'panes': {'viewer:0': ['a']},
            'layouts': {'viewer:0': 'nonsense'},
          },
        );
      expect(views.views.length, 1);
      expect(views.views.first.magnification, isNull);
      expect(views.views.first.region, isNull);
      expect(views.layoutOf(Panel.viewer.pane()), ViewLayout.one);
    });
  });

  /// How long a footage view's item is, in its own frames: what the render
  /// request carries, because the frontend is the side that has probed the
  /// file (docs/impl/multi-viewer.md §3.6).
  group('a footage view counts the frames of its item', () {
    BridgeMediaInfo facts({
      required int fpsNum,
      required int fpsDen,
      required int seconds,
      int den = 1,
    }) =>
        BridgeMediaInfo(
          width: 1920,
          height: 1080,
          fpsNum: fpsNum,
          fpsDen: fpsDen,
          duration: BridgeRational(num: seconds, den: den),
          channels: 0,
          sampleRate: 0,
          audioStreams: 0,
          isStill: false,
          startFrame: 0,
          startDropFrame: false,
        );

    test('a length at a rate is that many frames', () {
      expect(
          LumitUiState.framesOf(facts(fpsNum: 25, fpsDen: 1, seconds: 4)), 100);
      expect(
          LumitUiState.framesOf(
              facts(fpsNum: 24000, fpsDen: 1001, seconds: 5)),
          119);
      expect(
          LumitUiState.framesOf(
              facts(fpsNum: 24000, fpsDen: 1001, seconds: 2085, den: 1000)),
          50);
      final short = facts(fpsNum: 60, fpsDen: 1, seconds: 1683, den: 1000);
      expect(footageSourceFrames(short, 60, 1), 101);
    });
  });
}
