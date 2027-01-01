// How many bridge calls one interaction costs — the regression trap for FFI
// chatter.
//
// Every generated call crosses the seam through the handler, so counting there
// sees everything: property reads, schema fetches, renders. The budgets pin the
// *shape* of the panels' behaviour — a rebuild that re-reads the world shows up
// here as a number jumping, long before it shows up on a profiler as a slow
// click. Found the hard way: selecting a layer was traced at >200 calls,
// because both panels rebuilt wholesale and every widget re-asked the engine
// for everything it had already been told.
//
// The budgets are deliberately loose (roughly 2x the measured cost at the time
// of writing) so honest growth — a new column, another switch — does not trip
// them, while another rebuild-the-world regression does.

import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/project_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show
        effectPath,
        effectsPath,
        groupFoldPrefix,
        groupParamsPath,
        transformPath;
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/comp_graph.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/lens.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/state/animated_mask_paths.dart';
import 'package:lumit_flutter/state/comp_time.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/viewer_views.dart' show ViewLayout;
import 'package:lumit_flutter/state/dropper.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/state/viewer_view.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

class CountingHandler extends BaseHandler {
  final Map<String, int> calls = {};
  bool counting = false;

  bool _armed = false;

  void _tick(String name) {
    if (name.endsWith('stage_arm')) _armed = true;
    final key = _armed && !name.contains('_stage_') ? 'staged:$name' : name;
    if (name.endsWith('stage_disarm')) _armed = false;
    if (counting) calls[key] = (calls[key] ?? 0) + 1;
  }

  int get staged => calls.entries
      .where((e) => e.key.startsWith('staged:') || e.key.contains('_stage_'))
      .fold(0, (a, e) => a + e.value);

  int get total => calls.values.fold(0, (a, b) => a + b);

  void reset() => calls.clear();

  String ranking() {
    final entries = calls.entries.toList()
      ..sort((a, b) => b.value.compareTo(a.value));
    return entries.map((e) => '${e.value}x ${e.key}').join('\n');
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

/// Tap a widget near its left end rather than at its centre. A Timeline
/// fold-out row spans the whole outline, which is wider than the panels these
/// tests mount, so `tap` — which aims at the centre — lands off screen.
Future<void> tapNearLeft(WidgetTester tester, Finder finder) =>
    tester.tapAt(tester.getTopLeft(finder) + const Offset(5, 8));

void main() {
  final counter = CountingHandler();

  // Through the shared start-up, which also keeps a run away from this
  // machine's own settings file.
  setUpAll(() => initEngineForTests(handler: counter));

  group('Bridge call budget', () {
    testWidgets('selecting a layer costs a bounded number of bridge calls',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer().addEffect(name: 'blur');
      comp.addTextLayer().addEffect(name: 'sharpen');
      p.uiState.setSelectedComp(comp);
      final target = comp.getLayers().first;

      // The other layer starts selected, so the click below changes the
      // selection rather than setting it for the first time — the everyday
      // gesture, and the one that was traced at >200 calls.
      p.uiState.selectedLayer.value = comp.getLayers().last;

      counter
        ..reset()
        ..counting = true;
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(800, 600),
        child: Row(children: const [
          SizedBox(width: 500, height: 600, child: TimelinePanelFrb()),
          Expanded(child: EffectControlsPanelFrb()),
        ]),
      ));
      await tester.pump();
      await settleFrb(tester, minRounds: 8);
      counter.counting = false;
      // ignore: avoid_print
      print('MOUNT COST ${counter.total} calls\n${counter.ranking()}');

      // Twirl the target layer open — Transform and its effect too — which is
      // how a layer is actually being worked on when it gets clicked.
      final id = target.internallayerId.toString();
      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
      await tester.pump();
      // Near its left end, not its centre: a fold row spans the whole outline,
      // and the outline is wider than this panel (the render-time column
      // widened it again), so the row's centre is off screen.
      await tapNearLeft(
          tester, find.byKey(ValueKey<String>('tl-group-$id/transform')));
      await tester.pump();
      await settleFrb(tester, minRounds: 4, maxRounds: 8);

      counter
        ..reset()
        ..counting = true;
      // On the name, not the row's centre: the centre of a full outline row
      // lands on the blend dropdown, and a fixed offset lands on whichever
      // cell the column groups put there — the name cell is the safe target.
      final name =
          find.byKey(ValueKey<String>('tl-name-${target.internallayerId}'));
      await tester.tapAt(tester.getTopLeft(name) + const Offset(5, 8));
      await tester.pump(const Duration(milliseconds: 350));
      await settleFrb(tester, minRounds: 4, maxRounds: 8);
      counter.counting = false;

      expect(p.uiState.selectedLayer.value?.equals(layer: target), isTrue,
          reason: 'the click actually changed the selection');
      // ignore: avoid_print
      print('CLICK COST ${counter.total} calls\n${counter.ranking()}');
      // Measured at 5 with the read model in place and its revision check
      // folded to one per frame: a selection is pure interface state, so what
      // remains is that one check plus the ruler's own reads. The cap stays
      // roughly 2x measured so honest growth does not trip it.
      expect(
        counter.total,
        lessThan(12),
        reason: 'one click re-read far too much across the bridge:\n'
            '${counter.ranking()}',
      );
    });

    /// **Markers used to cost a bridge call per rebuild and one per frame of
    /// drag.** `get_markers` walked the whole list across the seam on every
    /// ruler build — sixty times a second while playback runs — and a drag
    /// committed a document write for every frame it crossed, which is what
    /// made dragging a flag feel heavy. The list is remembered in Dart until
    /// the document changes, and a drag writes once, on release.
    testWidgets('markers cost nothing per rebuild and one write per drag',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      p.uiState.setSelectedComp(comp);
      addMarkerFrb(comp, frame: 40, label: 'Chorus');

      tester.view.physicalSize = const Size(1280, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1280, 600),
        child: const TimelinePanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      counter
        ..reset()
        ..counting = true;
      for (var i = 1; i <= 10; i++) {
        p.uiState.playheadFrame.value = i;
        await tester.pump();
        tester.element(find.byType(TimelineRuler)).markNeedsBuild();
        await tester.pump();
      }
      counter.counting = false;
      // ignore: avoid_print
      print('MARKER REBUILD COST ${counter.total} calls\n${counter.ranking()}');
      final told = counter.calls['project_reference_note_playhead'] ?? 0;
      expect(told, 10);
      expect(
        counter.total - told,
        lessThan(4),
        reason: 'the ruler re-read the marker list on every rebuild:\n'
            '${counter.ranking()}',
      );

      final flag = find
          .byKey(ValueKey<String>('tl-marker-${markersOf(comp).single.id}'));
      counter
        ..reset()
        ..counting = true;
      await tester.drag(flag, const Offset(120, 0));
      await tester.pump();
      await settleFrb(tester, minRounds: 4, maxRounds: 8);
      counter.counting = false;
      // ignore: avoid_print
      print('MARKER DRAG COST ${counter.total} calls\n${counter.ranking()}');
      expect(
        counter.calls['composition_reference_set_markers'] ?? 0,
        1,
        reason: 'a drag must write the document once, on release:\n'
            '${counter.ranking()}',
      );
      expect(
        counter.total,
        lessThan(40),
        reason: 'dragging a marker re-read far too much:\n${counter.ranking()}',
      );

      // Adding one. Most of what this costs is the ordinary fan-out of *any*
      // document change — every panel re-reads what it draws — so the budget
      // that matters is the marker's own share of it, which is the read, the
      // write, and one time conversion per existing marker.
      counter
        ..reset()
        ..counting = true;
      addMarkerFrb(comp, frame: 90, label: '2');
      p.state.notifyDocumentChanged();
      await tester.pump();
      await settleFrb(tester, minRounds: 4, maxRounds: 8);
      counter.counting = false;
      // ignore: avoid_print
      print('MARKER ADD COST ${counter.total} calls\n${counter.ranking()}');
      // One write, and no more than one read per change wave - which is the
      // whole of what the markers cache promises (comp_time.dart: the list is
      // remembered until the document changes). Counted against the revision
      // reads rather than against a number, because how many waves a settle
      // takes is a property of the machine: two here, three on a CI runner,
      // and neither is a regression.
      expect(
        counter.calls['composition_reference_set_markers'] ?? 0,
        1,
        reason: 'adding a marker writes the list exactly once:\n'
            '${counter.ranking()}',
      );
      expect(
        counter.calls['composition_reference_get_markers'] ?? 0,
        lessThanOrEqualTo(
            counter.calls['composition_reference_document_revision'] ?? 0),
        reason: 'the marker list is re-read more than once per change wave, '
            'so the cache is not holding:\n${counter.ranking()}',
      );
    });

    /// **Dragging the zoom slider used to re-read the world per frame.**
    /// The zoom was a plain field, so every step of a drag — and every tick of
    /// a flight — rebuilt the whole panel: the work area came back across the
    /// bridge two to four times, the cache bar asked for the composition's
    /// whole cache map, and the outline rebuilt every row for a change that
    /// happens entirely to the right of the seam. That is the "super super
    /// laggy" the owner reported. Only the lane side listens to the
    /// zoom now, and the cache bar holds its read until a frame arrives.
    testWidgets('dragging the zoom slider asks the engine almost nothing',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      comp.addTextLayer();
      p.uiState.setSelectedComp(comp);

      tester.view.physicalSize = const Size(1280, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1280, 600),
        child: const TimelinePanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      double barWidth() => tester
          .getRect(
              find.byKey(ValueKey<String>('tl-bar-${layer.internallayerId}')))
          .width;
      final before = barWidth();
      final track =
          tester.getRect(find.byKey(const ValueKey('tl-zoom-slider')));
      counter
        ..reset()
        ..counting = true;
      // Eight steps along the track, the way a hand moves it — not one jump,
      // because the cost being guarded is *per step*. The first is spent
      // crossing the drag slop, which is what starts the drag.
      final gesture =
          await tester.startGesture(Offset(track.left + 2, track.center.dy));
      await tester.pump();
      for (var i = 0; i < 8; i++) {
        await gesture.moveBy(Offset(track.width / 10, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();
      counter.counting = false;

      // A drag that did nothing would cost nothing too, so say that it moved.
      expect(barWidth(), greaterThan(before),
          reason: 'the drag actually zoomed');
      // ignore: avoid_print
      print('ZOOM DRAG COST ${counter.total} calls\n${counter.ranking()}');

      expect(
        counter.calls['composition_reference_cached_frames'] ?? 0,
        lessThan(3),
        reason: 'the cache map was re-read while only the zoom moved:\n'
            '${counter.ranking()}',
      );
      expect(
        counter.calls['composition_reference_get_work_area'] ?? 0,
        lessThan(3),
        reason: 'the work area was re-read per step of the drag:\n'
            '${counter.ranking()}',
      );
      // Loose, in the house style, and the per-name budgets above are the
      // teeth: what must not happen is a count that scales with the number of
      // steps. The revision check the read model makes once a frame is most of
      // what is left here — the one per-frame crossing ui-performance §4.5
      // still wants gone, and the one the frb suite shows is load-bearing
      // (§7's WP-4 note), so it is WP-5's to move, not this budget's.
      expect(
        counter.total,
        lessThan(40),
        reason: 'a zoom drag re-read far too much:\n${counter.ranking()}',
      );
    });

    /// **A column-seam drag reaches the engine not at all**. Column
    /// widths are pure view state, and the owner's report of a lagging seam
    /// was the panel rebuilding whole on every pointer move — so what is
    /// guarded here is the seam's own bill: nought.
    testWidgets('a column-seam drag costs no bridge calls', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      comp.addTextLayer();
      p.uiState.setSelectedComp(comp);

      tester.view.physicalSize = const Size(1280, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1280, 600),
        child: const TimelinePanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final seam = find.byKey(const ValueKey('tl-seam-identity'));
      final before = tester.getRect(seam);
      counter
        ..reset()
        ..counting = true;
      final gesture = await tester.startGesture(before.center);
      await tester.pump(const Duration(milliseconds: 100));
      for (var i = 0; i < 60; i++) {
        await gesture.moveBy(const Offset(2, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();
      counter.counting = false;

      expect(tester.getRect(seam).left, greaterThan(before.left + 50),
          reason: 'the drag actually widened the column');
      // ignore: avoid_print
      print('SEAM DRAG COST ${counter.total} calls\n${counter.ranking()}');
      // **N = 4.** A sixty-move drag, and the only thing that may cross the
      // seam is the read model's once-a-frame revision check after the one
      // commit on release. Nothing per move, because nothing about a column
      // width is the document's.
      expect(
        counter.total,
        lessThanOrEqualTo(4),
        reason: 'a seam drag reached the engine at all:\n${counter.ranking()}',
      );
    });

    /// **A graph handle drag is bounded, and free where the picture cannot
    /// change**. The owner's report: dragging a tangent handle fired
    /// calls by the hundred per second wherever it was made. Two things bound
    /// it — the preview throttle, which coalesces the ticks between renders,
    /// and the span guard, which does not ask for a render at all when the
    /// playhead is outside the stretch an ease can change.
    testWidgets('a graph handle drag costs a bounded number of calls',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          // Eased on both sides, because a tangent handle is only drawn on a
          // bezier one — a linear key has no handle to take hold of.
          for (final f in [30, 90, 150])
            BridgeKeyframe(
              time: comp.timeOfFrame(frame: f),
              value: f.toDouble(),
              interpIn: easyEase,
              interpOut: easyEase,
            ),
        ]),
      );
      p.uiState.setSelectedComp(comp);

      tester.view.physicalSize = const Size(1280, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1280, 600),
        child: const TimelinePanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final id = layer.internallayerId;
      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
      await tester.pump();
      await tapNearLeft(
          tester, find.byKey(ValueKey<String>('tl-group-$id/transform')));
      await tester.pump();
      await tester.tap(find.text('Opacity'));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('tl-graph')));
      await tester.pump();
      await tester.tap(find.byKey(
          ValueKey<String>('graph-key-$id/transform/opacity@opacity#1')));
      await tester.pump();

      final handle = find.byKey(
          ValueKey<String>('graph-handle-$id/transform/opacity@opacity#1-out'));
      expect(handle, findsOneWidget,
          reason: 'a selected key draws its handles');

      Future<int> costOfDrag() async {
        counter
          ..reset()
          ..counting = true;
        final gesture = await tester.startGesture(tester.getCenter(handle));
        await tester.pump(const Duration(milliseconds: 100));
        for (var i = 0; i < 60; i++) {
          await gesture.moveBy(const Offset(0, -1));
          await tester.pump(const Duration(milliseconds: 8));
        }
        await gesture.up();
        await tester.pumpAndSettle();
        counter.counting = false;
        return counter.total;
      }

      // The playhead sits outside the two keys the ease runs between, so no
      // frame on screen can differ: the drag asks for no preview at all, and
      // the whole bill is the one commit on release.
      p.uiState.playheadFrame.value = 200;
      await tester.pump();
      final away = await costOfDrag();
      // ignore: avoid_print
      print('HANDLE DRAG (playhead away) $away calls\n${counter.ranking()}');
      // **N = 12** for a sixty-move drag: the commit, and the read model's
      // revision checks around it. Nothing per move.
      expect(away, lessThanOrEqualTo(12),
          reason: 'a handle drag away from the span it changes previewed '
              'anyway:\n${counter.ranking()}');

      // With the playhead between the two keys the previews are wanted — and
      // still bounded, because the throttle coalesces them.
      p.uiState.playheadFrame.value = 60;
      await tester.pump();
      final inside = await costOfDrag();
      // ignore: avoid_print
      print(
          'HANDLE DRAG (playhead inside) $inside calls\n${counter.ranking()}');
      // **N = 100** for the same sixty moves — the measured cost is 88, three
      // crossings a staged tick (arm, the write, disarm) at the throttle's
      // rate rather than one bill per move. What must never come back is a
      // count that scales with the moves: unthrottled, sixty of them cost
      // three calls each and the total lands past 180.
      expect(inside, lessThanOrEqualTo(100),
          reason: 'a handle drag previewed once per pointer move:\n'
              '${counter.ranking()}');
      expect(inside, greaterThan(away),
          reason: 'and it does preview where the picture can differ');
    });

    /// Hovering the Project panel used to re-fetch names (and once, the
    /// thumbnail) on every enter/exit, because each row asked the engine
    /// again on rebuild. The names ride in on the panel's walk and the
    /// thumbnails live in a RAM cache now, so moving the mouse across the
    /// rows must cost nothing at the seam.
    testWidgets('hovering project rows costs no bridge calls', (tester) async {
      final p = freshProject();
      p.state.project!.newComposition(name: 'Scene');
      p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      p.state.project!.importFootage(path: 'C:/clips/other.avi');

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: const ProjectPanelFrb(),
      ));
      // Let the probes (status, media info, thumbnails) finish and cache.
      await settleFrb(tester, minRounds: 8);

      final rows = [
        // The folder row is in here because it is the panel's drop target: a
        // drop target that asked the engine what it could offer per rebuild
        // would put the chatter back exactly where it was.
        find.text('Compositions'),
        find.text('Scene'),
        find.text('shot.mov'),
        find.text('other.avi'),
      ];
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: Offset.zero);
      addTearDown(mouse.removePointer);
      await tester.pump();

      counter
        ..reset()
        ..counting = true;
      for (var pass = 0; pass < 2; pass++) {
        for (final row in rows) {
          await mouse.moveTo(tester.getCenter(row));
          await tester.pump();
        }
      }
      counter.counting = false;

      expect(
        counter.total,
        0,
        reason: 'hovering re-read the engine:\n${counter.ranking()}',
      );
    });

    /// **A click re-read the whole document, and a folder re-read it again.**
    ///
    /// Reported by the owner (2026-09-01): "clicking an item (really noticeable
    /// on folders) feels very slow before the response". A click rebuilds the
    /// panel, and the rebuild walked every open row asking the engine for its
    /// name - the dearest question here, since answering it clones the whole
    /// item across the seam, layers and all for a composition. The name is
    /// cached with every other row fact now.
    ///
    /// The gate is that the cost does not scale with the document - which is
    /// what "really noticeable on folders" was.
    testWidgets('clicking a project row re-reads no names', (tester) async {
      final p = freshProject();
      p.state.project!.newComposition(name: 'Scene');
      p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      p.state.project!.importFootage(path: 'C:/clips/other.avi');

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: const ProjectPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      counter
        ..reset()
        ..counting = true;
      await tester.tap(find.text('shot.mov'));
      await tester.pump();
      counter.counting = false;
      // A tap arms the double-tap recogniser's own timer (the
      // click-versus-open rule); the test has to outlive it.
      await tester.pump(const Duration(milliseconds: 400));

      expect(
        counter.calls['item_reference_name'] ?? 0,
        0,
        reason: 'a click re-read item names:\n${counter.ranking()}',
      );
    });

    /// The Graph panel's whole canvas is arithmetic over one held read
    /// (docs/impl/node-graph.md §5): `getGraph` is asked when the
    /// selection or the document changes, and nothing about a box needs a
    /// second question. Moving the pointer over the canvas — over boxes, over
    /// sockets, over empty ground — must therefore cost nothing at all.
    testWidgets('hovering the Graph panel\'s canvas asks the engine nothing',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      layer.addEffect(name: 'blur');
      p.uiState.selectedLayer.value = layer;
      p.uiState.model.refresh();

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: const GraphPanelFrb(),
        size: const Size(900, 600),
      ));
      await settleFrb(tester, minRounds: 4);

      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: Offset.zero);
      addTearDown(mouse.removePointer);
      await tester.pump();

      counter
        ..reset()
        ..counting = true;
      for (var pass = 0; pass < 2; pass++) {
        for (final spot in [
          tester.getCenter(
              find.byKey(const ValueKey<String>('graph-node-source'))),
          tester
              .getCenter(find.byKey(const ValueKey<String>('graph-node-out'))),
          tester.getCenter(find.byKey(const ValueKey<String>('graph-zoom'))),
          const Offset(700, 500),
        ]) {
          await mouse.moveTo(spot);
          await tester.pump();
        }
      }
      counter.counting = false;

      expect(
        counter.total,
        0,
        reason: 'the canvas re-read the engine on a hover:\n'
            '${counter.ranking()}',
      );
    });

    /// The same claim for the **node graph's** canvas, which holds one
    /// `getNodeGraph` and works in arithmetic over it (§4.2). Its own test
    /// because it is a second canvas with its own read, and a hover over one
    /// that asked the engine anything would be the same regression twice.
    testWidgets('hovering the node graph canvas asks the engine nothing',
        (tester) async {
      final p = freshProject();
      final graph = p.state.project!.newNodeGraph(name: 'Graph');
      // Committed, so the hover crosses a canvas with a real box on it: a new
      // instance on its own is never in the document. Twirled open, so the
      // box draws its rows and their controls, which must cost nothing too.
      final made = graph.newGraphInstance(name: 'blur');
      final w = graph.getNodeGraph().wiring;
      graph.setNodeGraph(
        instances: [...graph.getNodeGraphInstances(), made],
        wiring: BridgeCompWiring(
          reads: w.reads,
          inputs: w.inputs,
          output: w.output,
          edges: w.edges,
          layout: w.layout,
          exposed: [made.id()],
          groups: w.groups,
        ),
      );
      p.uiState.setSelectedComp(graph);
      p.uiState.model.refresh();

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: const GraphPanelFrb(),
        size: const Size(900, 600),
      ));
      await settleFrb(tester, minRounds: 4);
      final out = graph.getNodeGraph().wiring.output;

      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: Offset.zero);
      addTearDown(mouse.removePointer);
      await tester.pump();

      counter
        ..reset()
        ..counting = true;
      for (var pass = 0; pass < 2; pass++) {
        for (final spot in [
          tester.getCenter(
              find.byKey(ValueKey<String>('graph-node-node:$out'))),
          tester.getCenter(
              find.byKey(const ValueKey<String>('comp-graph-canvas'))),
          const Offset(700, 500),
        ]) {
          await mouse.moveTo(spot);
          await tester.pump();
        }
      }
      counter.counting = false;

      expect(
        counter.total,
        0,
        reason: 'the node graph canvas re-read the engine on a hover:\n'
            '${counter.ranking()}',
      );
    });

    /// Twirling a layer open changes nothing in the document, so it should
    /// cost nothing at the seam. It used to cost a stack of
    /// `document_revision` calls: the read model checked whether the document
    /// had moved once per *getter*, and a rebuilding timeline reads several.
    testWidgets('twirling a layer open costs few bridge calls', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer().addEffect(name: 'blur');
      comp.addTextLayer();
      p.uiState.setSelectedComp(comp);
      final target = comp.getLayers().first;

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 700),
        child: const TimelinePanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final id = target.internallayerId.toString();
      counter
        ..reset()
        ..counting = true;
      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
      await tester.pump();
      await settleFrb(tester, minRounds: 2, maxRounds: 6);
      await tapNearLeft(
          tester, find.byKey(ValueKey<String>('tl-group-$id/transform')));
      await tester.pump();
      await settleFrb(tester, minRounds: 2, maxRounds: 6);
      counter.counting = false;

      // ignore: avoid_print
      print('TWIRL COST ${counter.total} calls\n${counter.ranking()}');
      expect(
        counter.total,
        lessThan(12),
        reason: 'opening a twirl re-read the engine:\n${counter.ranking()}',
      );
    });

    /// **A mask is asked about only when its interpolated shape is drawn**
    /// (ui-performance §4.5). The wireframe wants the shape the picture
    /// has, rather than the one the drawing tools last wrote, on exactly two
    /// conditions: the path is keyed, and the layer is outlined. Both are known
    /// here for nothing — `pathKeys` rides in the read model and the outline
    /// set is the selection — and asking anyway cost ~0.7 ms on every frame of
    /// every scrub of the owner's project, where three keyed masks sit on
    /// layers a scrub is not looking at.
    ///
    /// All three states are pinned, because any one alone is worthless: a
    /// still mask must cost nothing, an unselected keyed mask must cost
    /// nothing, and a **selected** keyed mask must still be asked per frame or
    /// the wireframe goes back to drawing where the shape was.
    testWidgets('a mask is asked about only while its drawn path moves',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      final maskId = UuidValue.fromString(const Uuid().v4());
      layer.addMask(
        mask: BridgeMask(
          id: maskId,
          name: 'Rectangle',
          vertices: const [
            BridgeVertex(
                x: 100, y: 100, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            BridgeVertex(
                x: 300, y: 100, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            BridgeVertex(
                x: 300, y: 300, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
          ],
          closed: true,
          inverted: false,
          opacity: const BridgeScalar.static_(100),
          mode: BridgeMaskMode.add,
          feather: const BridgeScalar.static_(0),
          vertexFeather: const [],
          expansion: const BridgeScalar.static_(0),
          pathKeys: const [],
        ),
      );
      p.uiState.setSelectedComp(comp);
      p.uiState.model.refresh();

      /// The Viewer's own question, asked the way the stage asks it: the held
      /// model and the outline set decide together, and thirty frames go by.
      int callsOverASweep() {
        final paths = AnimatedMaskPaths();
        final model = p.uiState.model;
        final outlined = p.uiState.outlinedLayerIds;
        final animated = model.heldLayers.any((entry) =>
            outlined.contains(entry.layer.internallayerId.toString()) &&
            entry.info.masks.any((m) => m.pathKeys.isNotEmpty));
        counter
          ..reset()
          ..counting = true;
        for (var frame = 0; frame < 30; frame++) {
          paths.refresh(
            comp: comp,
            frame: frame,
            revision: model.heldRevision,
            anyAnimated: animated,
          );
        }
        counter.counting = false;
        return counter.calls['composition_reference_animated_mask_paths_at'] ??
            0;
      }

      // The premise, stated as a measurement rather than assumed: a mask with
      // no path keys is listed at no frame, so an empty answer at one frame is
      // an empty answer at all of them.
      expect(comp.animatedMaskPathsAt(frame: 0), isEmpty);
      expect(comp.animatedMaskPathsAt(frame: 17), isEmpty);
      p.uiState.setSelection([layer]);
      expect(
        callsOverASweep(),
        0,
        reason: 'a scrub asked the engine about a mask that does not move',
      );

      // Key the path. Selected, the sweep must go back to asking: the vertices
      // it wants genuinely differ frame by frame now.
      layer.toggleMaskPathKey(id: maskId, time: comp.timeOfFrame(frame: 0));
      layer.toggleMaskPathKey(id: maskId, time: comp.timeOfFrame(frame: 60));
      p.uiState.model.refresh();
      expect(comp.animatedMaskPathsAt(frame: 17), isNotEmpty,
          reason: 'the path did not take keys, so the rest proves nothing');
      expect(
        callsOverASweep(),
        30,
        reason: 'a keyed mask stopped being read at the frame on screen, so '
            'the wireframe draws where the shape was, not where it is',
      );

      // And deselected — the state the owner's project scrubs in, where three
      // keyed masks sit on layers nothing is outlining — it costs nothing
      // again, because no outline is drawn to want the shape.
      p.uiState.setSelection(const []);
      expect(
        callsOverASweep(),
        0,
        reason: 'a scrub interpolated a mask on a layer nothing outlines',
      );
    });

    /// **The batch does not grow with the lanes.** The test above pins the
    /// shape on six rows; this one doubles the rows and asks for the same
    /// number of calls, which is the claim that actually matters — the owner's
    /// complaint was that scrubbing got worse the more lanes were open.
    testWidgets('a scrub costs the same with twice the rows open',
        (tester) async {
      tester.view.physicalSize = const Size(1000, 1100);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      Future<int> callsForScrub(int layers) async {
        final p = freshProject();
        final comp = p.state.project!.newComposition(name: 'Scene');
        for (var i = 0; i < layers; i++) {
          final layer = comp.addSolidLayer();
          final props = [
            BridgeTransformProp.opacity,
            BridgeTransformProp.rotation,
            BridgeTransformProp.scaleX,
          ];
          for (var j = 0; j < props.length; j++) {
            // A curve of its own per row, so no two rows ask the same question
            // — a document where every layer animates identically would batch
            // to one answer whatever the batching did.
            final lift = i * props.length + j + 1;
            layer.setTransform(
              prop: props[j],
              value: BridgeScalar.keyframed([
                for (final (f, v) in [(0, 20.0 + lift), (60, 80.0 + lift)])
                  BridgeKeyframe(
                    time: comp.timeOfFrame(frame: f),
                    value: v,
                    interpIn: const BridgeSideInterp.linear(),
                    interpOut: const BridgeSideInterp.linear(),
                  ),
              ]),
            );
          }
        }
        p.uiState.setSelectedComp(comp);
        await tester.pumpWidget(hostPanel(
          state: p.state,
          uiState: p.uiState,
          size: const Size(900, 1000),
          child: const TimelinePanelFrb(),
        ));
        await settleFrb(tester, minRounds: 8);
        for (final layer in comp.getLayers()) {
          final id = layer.internallayerId.toString();
          await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
          await tester.pump();
          await tapNearLeft(
              tester, find.byKey(ValueKey<String>('tl-group-$id/transform')));
          await tester.pump();
        }
        await settleFrb(tester, minRounds: 4, maxRounds: 8);

        // One move to bring this comp's rows into the batch — the very first
        // frame after a mount is the one nothing has been asked for yet — and
        // then the move that is measured. That is playback's steady state, and
        // it is what a scrub is after its first frame.
        p.uiState.playheadFrame.value = 17;
        await tester.pump();
        await settleFrb(tester, minRounds: 2, maxRounds: 6);

        // Three frames are measured and the cheapest is the answer. A settle
        // that takes one more wave pays one more call for it, and a runner
        // has taken three more at four layers than at two with nothing
        // dearer in the code. What a row costs is paid on every frame, so it
        // is in the cheapest one too.
        var cheapest = 1 << 30;
        for (final frame in [18, 19, 20]) {
          // Nothing remembered at the frame about to be asked for, or the
          // count would be answered out of memory and pass for free.
          clearCompTimeCache();
          counter
            ..reset()
            ..counting = true;
          p.uiState.playheadFrame.value = frame;
          await tester.pump();
          await settleFrb(tester, minRounds: 2, maxRounds: 6);
          counter.counting = false;
          // **The cold case, which is what a scrub actually is.** The memory
          // was emptied above, so this frame is one nothing has been asked
          // about — the state a sweep across an unvisited stretch is in on
          // every frame of it, and where `time_of_frame` used to cost ~0.6 ms
          // a frame (ui-performance §3.4). One crossing warms the page it
          // lands in.
          expect(
            counter.calls['composition_reference_time_of_frame'] ?? 0,
            0,
            reason: 'a frame nobody had asked about was converted on its own:\n'
                '${counter.ranking()}',
          );
          expect(
            counter.calls['composition_reference_times_of_frames'] ?? 0,
            lessThanOrEqualTo(1),
            reason: 'the page was warmed more than once for one frame:\n'
                '${counter.ranking()}',
          );
          cheapest = math.min(cheapest, counter.total);
        }
        return cheapest;
      }

      final few = await callsForScrub(2);
      final many = await callsForScrub(4);
      // ignore: avoid_print
      print('SCRUB COST 2 layers $few, 4 layers $many');
      // What this gate is for is **proportional** growth: twice the layers is
      // six more open rows, so a cost per row would show up as six more calls,
      // not one. An exact match is not available to assert - the settle's own
      // wave count is the machine's business, and a runner that takes one more
      // wave than this desk pays one more call for it either way, with or
      // without the extra rows.
      expect(many - few, lessThan(3),
          reason: 'the scrub got dearer as lanes were opened: '
              '$few calls at two layers, $many at four');
    });

    testWidgets('a moving playhead costs the rows a camera takes over nothing',
        (tester) async {
      const size = Size(900, 1000);
      tester.view
        ..physicalSize = size
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layers = [comp.addSolidLayer(), comp.addSolidLayer()];
      for (final layer in layers) {
        layer.addEffect(name: 'dof_pro');
        final id = '${layer.internallayerId}';
        p.uiState.folds.timelineOpen.addAll([
          id,
          effectsPath(id),
          effectPath(id, '${layer.getEffects().single.id()}'),
        ]);
      }
      final group = comp.groupLayers(
          layerIds: [for (final l in layers) l.internallayerId], name: 'Band');
      comp.setGroupPassThrough(group: group, enabled: false);
      comp.addGroupEffect(group: group, name: 'dof_pro');
      final root = groupFoldPrefix(group);
      p.uiState.folds.timelineOpen.addAll([
        root,
        groupParamsPath(group),
        effectsPath(root),
        effectPath(root, '${comp.getGroupEffects(group: group).single.id()}'),
      ]);
      final camera = comp.addCameraLayer()
        ..setCameraZoom(
            zoom: BridgeScalar.keyframed([
          for (final (f, v) in [(0, 1000.0), (90, 4000.0)])
            BridgeKeyframe(
              time: comp.timeOfFrame(frame: f),
              value: v,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]));
      camera.setCameraSettingsAndLens(
          settings: camera.getCameraSettings()!,
          lens: const BridgeCameraLensChoice(
              drives: true, lensModel: 17, character: 1));
      p.uiState.setSelectedComp(comp);

      Iterable<EffectParamRowFrb> rows(String param) =>
          tester.widgetList<EffectParamRowFrb>(find.byWidgetPredicate((w) =>
              w is EffectParamRowFrb &&
              w.param.id == param &&
              '${w.key}'.contains('tl-fx-')));
      Future<List<int>> reads(Iterable<int> frames) async {
        final each = <int>[];
        for (final frame in frames) {
          counter
            ..reset()
            ..counting = true;
          p.uiState.playheadFrame.value = frame;
          await tester.pump(const Duration(milliseconds: 40));
          counter.counting = false;
          each.add(
              counter.calls['layer_reference_camera_lens_rows'] ?? 0);
        }
        return each;
      }

      const both = Row(children: [
        SizedBox(width: 500, child: TimelinePanelFrb()),
        Expanded(child: EffectControlsPanelFrb()),
      ]);
      for (final (Widget panel, header, live) in [
        (const TimelinePanelFrb(), null, 0),
        (both, null, 1),
        (both, group, 0),
      ]) {
        p.uiState.setSelection([if (header == null) layers.first]);
        p.uiState.selectedGroupHeader.value = header;
        p.uiState.playheadFrame.value = 0;
        await tester.pumpWidget(const SizedBox());
        await tester.pumpWidget(hostPanel(
            state: p.state, uiState: p.uiState, size: size, child: panel));
        await settleFrb(tester, minRounds: 8);
        List<EffectParamRowFrb> drawn() =>
            [...rows('focal_mm'), ...rows('fstop'), ...rows('sensor')];
        expect(drawn(), hasLength(9));
        expect(drawn().every((r) => !r.enabled), isTrue);

        for (final playing in [false, true]) {
          p.uiState.playing.value = playing;
          await settleFrb(tester);
          final before = drawn();
          expect(await reads([for (var f = 1; f < 31; f++) f]),
              List.filled(30, live));
          for (final (i, row) in drawn().indexed) {
            expect(identical(row, before[i]), isTrue);
          }
          p.uiState.playing.value = false;
          await tester.pump(const Duration(milliseconds: 300));
          expect(drawn().first.value, isNot(before.first.value));
          expect(identical(drawn().last, before.last), isTrue);
          p.uiState.playheadFrame.value = 0;
          await tester.pump(const Duration(milliseconds: 300));
        }
      }
    });

    /// **The Viewer must ask the engine nothing to show a frame it has.**
    ///
    /// A frame arriving moves the playhead and rebuilds the Viewer's bar. That
    /// bar used to ask two questions on each rebuild: `playback_tier` (twice —
    /// two widgets show the tier) and `viewer_transport`, which reports what
    /// this build compiled to and is thus a constant. At 24 fps that was ~72
    /// calls a second before playback did anything of use, and it grew with the
    /// rate: a 60 fps composition paid 180.
    ///
    /// The tier rides in on the frame now, and the transport is read once.
    /// Neither question crosses the boundary on a rebuild, thus the budget is
    /// zero and not "a few".
    testWidgets('a rebuilt Viewer bar asks the engine nothing', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      p.uiState.setSelectedComp(comp);

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      counter
        ..reset()
        ..counting = true;
      // What a frame arriving does: the playhead moves, and the tier the frame
      // was made at is published. Ten of them, which is under half a second of
      // playback.
      for (var frame = 1; frame <= 10; frame++) {
        p.uiState.playheadFrame.value = frame;
        p.uiState.previewTier.value = frame.isEven ? 2 : 1;
        await tester.pump();
      }
      counter.counting = false;

      // ignore: avoid_print
      print('VIEWER BAR COST ${counter.total} calls\n${counter.ranking()}');
      expect(
        counter.calls['composition_reference_playback_tier'] ?? 0,
        0,
        reason: 'the tier rides in on the frame; nobody asks for it',
      );
      expect(
        counter.calls['viewer_transport'] ?? 0,
        0,
        reason: 'a compile-time constant is read once, not per frame',
      );
      // The exposure box and the tone-map switch are told to the engine
      // when they *change*, and are drawn from the value the frontend already
      // holds. A rebuild must not restate them: that would be a call per frame
      // for a setting that has not moved, and every one of them would ask for
      // the frame again in turn.
      expect(
        counter.calls['composition_reference_set_display_view'] ?? 0,
        0,
        reason: 'the display view is pushed on change, never on a rebuild',
      );
      // What is left is one `render_frame` for each move of the playhead —
      // the request the move is for. Measured at 10 for 10 frames; the cap is
      // two for each frame, so honest growth does not trip it.
      expect(
        counter.total,
        lessThanOrEqualTo(20),
        reason: 'a frame arriving re-read the engine:\n${counter.ranking()}',
      );
      // Ten renders were asked for; let the last of them come back before the
      // test ends, or the progress tracker's timer is still pending. Waiting on
      // the condition rather than a round count keeps this independent of how
      // long a frame happens to take — which under the load of the whole suite
      // is longer than for this file alone, and is why it failed there and
      // passed here.
      await settleFrb(
        tester,
        until: () => p.uiState.previewProgress.idle,
        maxRounds: 100,
      );
    });

    /// **A Viewer that has grown asks for the frame again**.
    ///
    /// On Auto the scale a frame is rendered at is whatever the panel could
    /// show when it laid itself out, and the first layout of a session happens
    /// at whatever size the window opened at. Nothing re-requested the frame
    /// when the panel then grew — growing a panel is neither an edit nor a move
    /// of the playhead — so the first picture stayed at the coarser scale until
    /// something else happened to move.
    ///
    /// This lives among the budgets because it is one: the fix asks for a frame
    /// from a layout, and a layout runs constantly. The count is what says it
    /// asks once for the change rather than once per frame.
    testWidgets('a Viewer that grows asks for the frame again', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      p.uiState.setSelectedComp(comp);
      // Auto is the tier that follows the panel, so it is the one a resize can
      // change the render scale of at all; Full is the default now, and on a
      // fixed tier a resize correctly asks for nothing.
      p.uiState.setPreviewResolution(PreviewResolution.auto);

      final width = ValueNotifier<double>(400);
      addTearDown(width.dispose);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1200, 700),
        child: ValueListenableBuilder<double>(
          valueListenable: width,
          builder: (context, w, _) => Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: w,
              height: 700,
              child: const ViewerPanelFrb(),
            ),
          ),
        ),
      ));
      await settleFrb(tester, minRounds: 8);
      final narrow = p.uiState.viewerScale;

      counter
        ..reset()
        ..counting = true;
      width.value = 1100;
      // Two frames: the layout that measures the wider panel, then the one the
      // request it schedules is made on.
      await tester.pump();
      await tester.pump();
      counter.counting = false;

      expect(p.uiState.viewerScale, greaterThan(narrow),
          reason: 'the wider panel can show more of the composition');
      expect(
        counter.calls['composition_reference_render_frame'] ?? 0,
        greaterThan(0),
        reason: 'the picture stayed at the scale the window opened at:\n'
            '${counter.ranking()}',
      );
      expect(
        counter.calls['composition_reference_render_frame'] ?? 0,
        lessThanOrEqualTo(2),
        reason: 'a layout asked for a frame every time it ran:\n'
            '${counter.ranking()}',
      );

      await settleFrb(
        tester,
        until: () => p.uiState.previewProgress.idle,
        maxRounds: 100,
      );
    });

    /// **Panning the picture must ask the engine nothing.**
    ///
    /// A pan moves where the picture is drawn and changes nothing else, but it
    /// rebuilt the whole panel — which re-read the composition's settings, its
    /// size, and every layer's source item, once per movement of the pointer.
    /// At the rate a mouse reports that was hundreds of calls a second, one of
    /// them walking the whole layer list, to re-answer questions only an edit
    /// can change.
    testWidgets('panning with the Hand tool asks the engine nothing',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      for (var i = 0; i < 3; i++) {
        comp.addSolidLayer();
      }
      p.uiState.setSelectedComp(comp);
      p.uiState.tools.select(ToolMode.hand);

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final centre = tester.getCenter(find.byType(ViewerPanelFrb));
      final gesture = await tester.startGesture(centre);
      // Let the mount's own traffic finish before the count starts: what is
      // being measured is the cost of the *movement*, not of what the panel was
      // still doing when the pointer went down.
      await settleFrb(tester, minRounds: 4);

      counter
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await gesture.moveBy(const Offset(3, 2));
        // **With time on the clock.** A bare `pump()` does not advance it, so
        // every frame carries the same timestamp — and code that groups its
        // work "once per frame" then sees one frame for the whole gesture and
        // this test sees a cost that does not exist in a running application.
        await tester.pump(const Duration(milliseconds: 16));
      }
      counter.counting = false;
      await gesture.up();
      await tester.pump();

      // ignore: avoid_print
      print('PAN COST ${counter.total} calls\n${counter.ranking()}');
      // Twenty movements, and the composition is read **at most once** in all
      // of them — the once being an edit event arriving mid-gesture and
      // dropping the held answers, which is exactly what should drop them.
      // Before this it was one read per movement, and the layer walk with it.
      expect(
        counter.calls['composition_reference_get_settings'] ?? 0,
        lessThanOrEqualTo(1),
        reason: 'the panel re-read the composition as the pointer moved:\n'
            '${counter.ranking()}',
      );
      expect(
        counter.calls['composition_reference_get_layers'] ?? 0,
        lessThanOrEqualTo(1),
        reason: 'the panel walked the layers as the pointer moved:\n'
            '${counter.ranking()}',
      );
      // Measured at 7 for twenty movements. The cap is what one invalidation
      // costs on a three-layer composition, with room for a fourth layer.
      expect(
        counter.total,
        lessThan(12),
        reason: 'a pan re-read the composition:\n${counter.ranking()}',
      );
    });

    /// **3D boxes ask for the camera once a frame, and never on a pan or a
    /// hover.** The camera's rows are held per Viewer against the frame, the
    /// document and the view, and asked for only once a 3D box is drawn. The
    /// selected light's wireframe is held the same way.
    testWidgets('3D boxes ask for the camera once a frame and no more',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layers = [
        for (var i = 0; i < 3; i++)
          comp.addSolidLayer()
            ..setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true),
      ];
      comp.addCameraLayer();
      final light = comp.addLightLayer(kind: 1);
      p.uiState.setSelectedComp(comp);
      p.uiState.setSelection([layers.first, light]);
      p.uiState.tools.select(ToolMode.hand);

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);
      const rows = 'composition_reference_view_projection';

      final centre = tester.getCenter(find.byType(ViewerPanelFrb));
      final pan = await tester.startGesture(centre);
      await settleFrb(tester, minRounds: 4);
      counter
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await pan.moveBy(const Offset(3, 2));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await pan.up();
      p.uiState.tools.select(ToolMode.select);
      await tester.pump();
      final hover = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await hover.addPointer(location: centre);
      for (var i = 0; i < 20; i++) {
        await hover.moveBy(const Offset(4, 3));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await hover.removePointer();
      counter.counting = false;
      expect(counter.calls[rows] ?? 0, 0,
          reason: 'a pan or a hover asked for the camera:\n'
              '${counter.ranking()}');
      expect(counter.calls['composition_reference_wireframes'] ?? 0, 0,
          reason: 'a pan or a hover asked for the wireframes:\n'
              '${counter.ranking()}');

      counter
        ..reset()
        ..counting = true;
      for (var frame = 1; frame <= 5; frame++) {
        p.uiState.playheadFrame.value = frame;
        await tester.pump(const Duration(milliseconds: 16));
      }
      counter.counting = false;
      // At least once, or the selected box was never drawn through the
      // camera, and no more than once a frame.
      expect(counter.calls[rows] ?? 0, inInclusiveRange(1, 5),
          reason: 'five frame steps asked for the camera:\n'
              '${counter.ranking()}');
      expect(counter.calls['composition_reference_wireframes'] ?? 0,
          inInclusiveRange(1, 5),
          reason: 'five frame steps asked for the wireframes:\n'
              '${counter.ranking()}');
    });

    /// **A 3D arrow drag asks for no camera and writes once.** The arrows are
    /// worked out from the rows the boxes already hold, so a drag costs a
    /// throttled preview and one op on release, however far it goes.
    testWidgets('a 3D arrow drag writes once and asks for no camera',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer()
        ..setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      comp.addCameraLayer();
      p.uiState.setSelectedComp(comp);
      p.uiState.setSelection([layer]);
      p.uiState.tools.select(ToolMode.select);
      p.uiState.focusPictureProperty(
          transformPath(layer.internallayerId.toString()));

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final gizmo = find.byKey(const ValueKey('viewer-gizmo'));
      final painter = tester.widget<CustomPaint>(gizmo).painter as dynamic;
      final arrows = (painter.handles3d as List).single.gizmo;
      final box = tester.renderObject<RenderBox>(gizmo);
      final from = box.localToGlobal(Offset.lerp(
          arrows.centre as Offset, arrows.tips[0] as Offset, 0.7)!);
      double x() =>
          sampledScalar(layer.getTransform().positionX, timeOfFrame(comp, 0));
      final was = x();
      final drag =
          await tester.startGesture(from, kind: PointerDeviceKind.mouse);
      counter
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await drag.moveBy(const Offset(4, 0));
        await tester.pump(const Duration(milliseconds: 16));
      }
      counter.counting = false;
      const rows = 'composition_reference_view_projection';
      expect(counter.calls[rows] ?? 0, 0,
          reason: 'the drag asked for the camera:\n${counter.ranking()}');
      expect(counter.calls['layer_reference_set_transforms'] ?? 0, 0,
          reason: 'the drag wrote before it was let go');
      final previews = counter.calls['project_reference_stage_disarm'] ?? 0;
      expect(previews, inInclusiveRange(1, 20),
          reason: 'the drag previewed more than once a move:\n'
              '${counter.ranking()}');
      // Measured at nothing else: the stage rebuilds per move from what it
      // holds.
      expect(counter.total - counter.staged, lessThanOrEqualTo(1),
          reason: 'the drag re-read the document:\n${counter.ranking()}');

      counter
        ..reset()
        ..counting = true;
      await drag.up();
      await tester.pump();
      counter.counting = false;
      expect(counter.calls['layer_reference_set_transforms'], 1);
      expect(x(), greaterThan(was + 40),
          reason: 'the arrow moved the layer along x');
    });

    /// **Nor does a ring drag.** The Rotation tool's rings are measured on
    /// the same held rows, and the turn is written once.
    testWidgets('a 3D ring drag writes once and asks for no camera',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer()
        ..setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      comp.addCameraLayer();
      p.uiState.setSelectedComp(comp);
      p.uiState.setSelection([layer]);
      p.uiState.tools.select(ToolMode.rotate);

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final paint = find.byWidgetPredicate((w) =>
          w is CustomPaint &&
          w.painter.runtimeType.toString() == '_RotateCursorPainter');
      final rings =
          (tester.widget<CustomPaint>(paint).painter as dynamic).rings;
      final ring = (rings.rings[2] as List).first as List<Offset>;
      final box = tester.renderObject<RenderBox>(paint);
      // Away from where the edge-on X and Y rings cross it.
      final drag = await tester.startGesture(box.localToGlobal(ring[8]),
          kind: PointerDeviceKind.mouse);
      counter
        ..reset()
        ..counting = true;
      for (var k = 9; k <= 24; k++) {
        await drag.moveTo(box.localToGlobal(ring[k]));
        await tester.pump(const Duration(milliseconds: 16));
      }
      counter.counting = false;
      expect(counter.calls['composition_reference_view_projection'] ?? 0, 0,
          reason: 'the turn asked for the camera:\n${counter.ranking()}');
      expect(counter.calls['layer_reference_set_transforms'] ?? 0, 0,
          reason: 'the turn wrote before it was let go');

      counter
        ..reset()
        ..counting = true;
      await drag.up();
      await tester.pump();
      counter.counting = false;
      expect(counter.calls['layer_reference_set_transforms'], 1);
      // The Rotation tool turns the Orientation, as After Effects' does.
      expect(
          sampledScalar(layer.getTransform().depth!.orientationZ,
              timeOfFrame(comp, 0)),
          isNot(0),
          reason: 'the ring turned the layer');
    });

    /// **Nor must a pick drag** (docs/07 §6.1). A window is 129 pixels a side
    /// and the magnifier's 9×9 is cut out of it in Dart, so a sweep across the
    /// picture is meant to cost the engine *nothing at all* until the pointer
    /// nears the window's edge. That is the whole reason a window is read
    /// rather than a pixel: on the far side of `sample_pixels` a read that
    /// misses everything held composites the picture, and a composite per
    /// pointer move is what the window exists to prevent.
    testWidgets('a pick drag reads nothing while its window covers it',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      p.uiState.setSelectedComp(comp);

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final picked = <DropperSample>[];
      p.uiState.armDropper(DropperArm(
        id: 'test',
        reads: DropperReads.colour,
        label: 'Key colour',
        onPick: picked.add,
      ));
      // A window centred on a raster smaller than itself, so it answers for
      // anywhere the pointer can go and no read is due on any of the moves
      // below. The pixels do not matter; the covering does.
      p.uiState.dropperRevision = p.uiState.model.heldRevision;
      p.uiState.dropperPatch.value = BridgeSampledPixels(
        window: dropperWindow,
        rgba: Uint8List(dropperWindow * dropperWindow * 4),
        width: 40,
        height: 30,
        x: 20,
        y: 15,
        frame: 0,
        view: 0,
        layerAlone: false,
      );
      await tester.pump();

      final centre = tester.getCenter(find.byType(ViewerPanelFrb));
      final gesture = await tester.startGesture(centre);
      await settleFrb(tester, minRounds: 4);

      counter
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await gesture.moveBy(const Offset(3, 2));
        await tester.pump(const Duration(milliseconds: 16));
      }
      counter.counting = false;
      await gesture.up();
      await tester.pump();

      expect(picked.length, 1,
          reason: 'the gesture really was a pick on the picture');
      // ignore: avoid_print
      print('PICK DRAG COST ${counter.total} calls\n${counter.ranking()}');
      expect(
        counter.calls['composition_reference_sample_pixels'] ?? 0,
        0,
        reason: 'the drag re-read pixels it already held:\n'
            '${counter.ranking()}',
      );
      expect(
        counter.total,
        lessThan(12),
        reason: 'a pick drag asked the engine things:\n${counter.ranking()}',
      );
    });

    /// **Nor must moving the pointer with a camera tool in hand.**
    ///
    /// That layer redraws on every movement — its pointer is drawn, so it has
    /// to — and finding the active camera reads the layer's focal distance and
    /// the composition's rate across the bridge. Hovering the picture was
    /// making both, dozens of times a second, without a button being pressed.
    testWidgets('hovering with a camera tool armed asks the engine nothing',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      comp.addCameraLayer();
      p.uiState.setSelectedComp(comp);
      p.uiState.tools.select(ToolMode.cameraOrbit);
      p.uiState.model.refresh();

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: Offset.zero);
      addTearDown(mouse.removePointer);
      final centre = tester.getCenter(find.byType(ViewerPanelFrb));
      await mouse.moveTo(centre);
      await tester.pump();

      // Orbiting round the scene walks the boxes for its mark, once, and
      // then holds it like the camera.
      for (final pivot in [CameraPivot.cursor, CameraPivot.scene]) {
        p.uiState.tools.cameraPivot = pivot;
        await mouse.moveTo(centre + const Offset(1, 1));
        await tester.pump(const Duration(milliseconds: 16));
        counter
          ..reset()
          ..counting = true;
        for (var i = 0; i < 20; i++) {
          await mouse.moveTo(centre + Offset(i * 3.0, i * 2.0));
          // Real frames, with time between them — see the note in the pan
          // test above. Without it this test measured zero while the tool was
          // asking the engine for the document's revision on every frame.
          await tester.pump(const Duration(milliseconds: 16));
        }
        counter.counting = false;

        // ignore: avoid_print
        print('CAMERA HOVER COST ($pivot) ${counter.total} calls\n'
            '${counter.ranking()}');
        expect(
          counter.total,
          0,
          reason: 'hovering re-found the camera:\n${counter.ranking()}',
        );
      }
    });

    /// **A 3D viewport moves with the mouse and no tool, and costs what a
    /// view's own camera drag costs.** Hovering it asks nothing, and a right
    /// button orbit asks for the new view and its outlines, not the world.
    testWidgets('a 3D viewport asks nothing on hover and little to orbit',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp
          .addSolidLayer()
          .setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      comp.addCameraLayer();
      p.uiState.views.viewportPanes.add((panel: Panel.viewer, instance: 0));
      p.uiState.setSelectedComp(comp);
      p.uiState.model.refresh();

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);
      expect(p.uiState.viewOf(p.uiState.activeViewId), ViewerView.free);

      final centre = tester.getCenter(find.byType(ViewerPanelFrb));
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: centre);
      addTearDown(mouse.removePointer);
      await mouse.moveTo(centre + const Offset(1, 1));
      await tester.pump(const Duration(milliseconds: 16));
      counter
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await mouse.moveTo(centre + Offset(i * 3.0, i * 2.0));
        await tester.pump(const Duration(milliseconds: 16));
      }
      counter.counting = false;
      // ignore: avoid_print
      print('VIEWPORT HOVER COST ${counter.total} calls\n${counter.ranking()}');
      expect(counter.total, 0,
          reason: 'hovering a viewport asked the engine:\n${counter.ranking()}');

      final right = await tester.createGesture(
          kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
      await mouse.removePointer();
      await right.addPointer(location: centre);
      await right.down(centre);
      await tester.pump(const Duration(milliseconds: 16));
      counter
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await right.moveBy(const Offset(4, 1));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await right.up();
      await tester.pump(const Duration(milliseconds: 16));
      counter.counting = false;
      await right.removePointer();
      await mouse.addPointer(location: centre);
      // ignore: avoid_print
      print('VIEWPORT ORBIT COST ${counter.total} calls\n${counter.ranking()}');
      // About 75 for twenty moves when this was written.
      expect(counter.total, lessThanOrEqualTo(90),
          reason: 'an orbit asked too much:\n${counter.ranking()}');
    });

    /// **Nor must fronting a composition, while nobody is looking through
    /// anything.**
    ///
    /// The Viewer's exposure and tone map are per composition, so fronting one
    /// is what puts its view on the renderer — but a view that is neutral onto
    /// a renderer already neutral is nothing to say and nothing to undo, and
    /// the ask for the frame that followed it was a second whole composite on
    /// top of the one the fronting itself asks for. That is every tab click in
    /// every session where neither control has been touched.
    testWidgets('fronting a comp costs no extra frame while neutral',
        (tester) async {
      final p = freshProject();
      final a = p.state.project!.newComposition(name: 'A');
      a.addSolidLayer();
      final b = p.state.project!.newComposition(name: 'B');
      b.addSolidLayer();
      p.uiState.setSelectedComp(a);
      p.uiState.model.refresh();

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      counter
        ..reset()
        ..counting = true;
      p.uiState.setSelectedComp(b);
      await tester.pump();
      p.uiState.setSelectedComp(a);
      await tester.pump();
      counter.counting = false;

      // ignore: avoid_print
      print('NEUTRAL FRONTING COST ${counter.total} calls\n'
          '${counter.ranking()}');
      expect(
        counter.calls['composition_reference_set_display_view'] ?? 0,
        0,
        reason: 'a neutral view was pushed onto a neutral renderer:\n'
            '${counter.ranking()}',
      );
      // One composite per fronting is the picture the user asked to see. Two
      // is the frame plus the one the view push added behind it.
      expect(
        counter.calls['composition_reference_render_frame'] ?? 0,
        lessThanOrEqualTo(2),
        reason: 'fronting asked for the frame twice:\n${counter.ranking()}',
      );
    });

    testWidgets('two views of one comp share its exposure', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'A')..addSolidLayer();
      p.uiState.setSelectedComp(comp);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      p.uiState.views.setLayout(Panel.viewer.pane(), ViewLayout.twoAcross);
      await settleFrb(tester, minRounds: 8);

      counter
        ..reset()
        ..counting = true;
      p.uiState.setViewerStops(1);
      await tester.pump();
      counter.counting = false;
      expect(counter.calls['composition_reference_set_viewer_look'], 2,
          reason: counter.ranking());
    });

    testWidgets('a Source view draws again when its footage is read another way',
        (tester) async {
      final p = freshProject();
      final dir = Directory.systemTemp.createTempSync('lumit-source-view');
      addTearDown(() => dir.deleteSync(recursive: true));
      final clip = p.state.project!.importFootage(
          path: (File('${dir.path}/wide.ppm')
                ..writeAsBytesSync(
                    [...'P6\n4 2\n255\n'.codeUnits, ...List.filled(24, 9)]))
              .path);
      p.uiState.setSelectedComp(p.state.project!.newComposition(name: 'A'));
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      p.uiState
        ..showSourceView()
        ..openFootageView(clip);
      await settleFrb(tester, until: () => p.uiState.itemFacts(clip) != null);
      await settleFrb(tester, minRounds: 8);

      counter
        ..reset()
        ..counting = true;
      clip.setColourSpace(space: 'Raw');
      await settleFrb(tester, minRounds: 8);
      counter.counting = false;
      expect(counter.calls['footage_reference_render_view'], 1,
          reason: counter.ranking());
    });

    /// **A path drag shows the picture it is making.**
    ///
    /// Dragging a point used to move the wireframe and leave the picture until
    /// the release, so an edit to a shape was a guess right up to the moment it
    /// was committed. The preview is throttled like every other live drag, so
    /// what this pins is that it happens at all — and that it stays a preview
    /// rather than a write.
    testWidgets('dragging a path point previews the picture', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final item = UuidValue.fromString(const Uuid().v4());
      final shape = comp.addShapeLayer(
        name: 'Square',
        contents: [
          BridgeShapeItem(
            id: item,
            name: 'Rectangle',
            vertices: const [
              BridgeVertex(
                  x: 400, y: 200, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
              BridgeVertex(
                  x: 600, y: 200, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
              BridgeVertex(
                  x: 600, y: 400, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
              BridgeVertex(
                  x: 400, y: 400, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            ],
            closed: true,
            fill: const BridgeColour(
                r: BridgeScalar.static_(1),
                g: BridgeScalar.static_(1),
                b: BridgeScalar.static_(1),
                a: BridgeScalar.static_(1)),
            stroke: null,
            strokeWidth: const BridgeScalar.static_(0),
            opacity: const BridgeScalar.static_(100),
            dashes: const [],
            dashOffset: const BridgeScalar.static_(0),
            gradient: 0,
            gradientColour: null,
            gradientStartX: const BridgeScalar.static_(0),
            gradientStartY: const BridgeScalar.static_(0),
            gradientEndX: const BridgeScalar.static_(0),
            gradientEndY: const BridgeScalar.static_(0),
            gradientStartOpacity: const BridgeScalar.static_(100),
            gradientEndOpacity: const BridgeScalar.static_(100),
            gradientStartPosition: const BridgeScalar.static_(0),
            gradientEndPosition: const BridgeScalar.static_(100),
            gradientMidpoints: Float64List(0),
            gradientHighlight: const BridgeScalar.static_(0),
            gradientHighlightAngle: const BridgeScalar.static_(0),
            gradientStops: const [],
            gradientMixing: 0,
            combine: 0,
            hidden: false,
            fillHidden: false,
            strokeHidden: false,
            keepWidth: false,
            pathKeys: const [],
          ),
        ],
      );
      p.uiState
        ..setSelectedComp(comp)
        ..setSelection([shape]);
      p.uiState.selectedProperties.value = [
        '${shape.internallayerId}/contents/$item/path'
      ];
      p.uiState.model.refresh();

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 600),
        child: const ViewerPanelFrb(),
      ));
      await settleFrb(tester, minRounds: 8);

      // Where the art is drawn: its own coordinates, because a shape layer's
      // box starts at the art's own corner.
      // Measured rather than worked out from the panel less a bar height: the
      // Viewer wears a header strip as well as a bottom bar.
      final stage = tester.getRect(find.byKey(const ValueKey('viewer-stage')));
      final size = comp.getSize();
      final w = size.width.toDouble();
      final h = size.height.toDouble();
      final scale = math.min(stage.width / w, stage.height / h);
      final fitted = Rect.fromCenter(
        center: stage.center,
        width: w * scale,
        height: h * scale,
      );
      final at = Offset(
        fitted.left + 400 / w * fitted.width,
        fitted.top + 200 / h * fitted.height,
      );

      final gesture = await tester.startGesture(at);
      await settleFrb(tester, minRounds: 4);
      counter
        ..reset()
        ..counting = true;
      for (var i = 0; i < 20; i++) {
        await gesture.moveBy(const Offset(3, 2));
        await tester.pump(const Duration(milliseconds: 16));
      }
      counter.counting = false;
      await gesture.up();
      await tester.pump();

      // ignore: avoid_print
      print('POINT DRAG COST ${counter.total} calls\n${counter.ranking()}');
      expect(
        counter.calls['project_reference_stage_disarm'] ?? 0,
        greaterThan(0),
        reason: 'the drag showed no picture until it was let go:\n'
            '${counter.ranking()}',
      );
      expect(
        counter.calls['layer_reference_set_shape_contents'] ?? 0,
        0,
        reason: 'a drag previews and commits once, on release',
      );
      // Twenty movements, throttled: each staged tick's four crossings,
      // not a request per pointer report (measured 36).
      expect(
        counter.total,
        lessThan(45),
        reason: 'a point drag asked the engine too often:\n'
            '${counter.ranking()}',
      );
    });

    testWidgets('a bar drag previews the picture whatever the layer count',
        (tester) async {
      Future<int> costOfDrag(int others) async {
        final p = freshProject();
        final comp = p.state.project!.newComposition(name: 'Scene');
        for (var i = 0; i < others; i++) {
          comp.addSolidLayer();
        }
        final layer = comp.addSolidLayer();
        p.uiState.setSelectedComp(comp);
        p.uiState.model.refresh();
        await tester.pumpWidget(hostPanel(
          state: p.state,
          uiState: p.uiState,
          size: const Size(1100, 600),
          child: const TimelinePanelFrb(),
        ));
        await settleFrb(tester, minRounds: 8);

        final bar = find.byKey(
            ValueKey<String>('tl-bar-fill-${layer.internallayerId}'));
        final was = layer.getInfo().inFrame;
        final gesture = await tester.startGesture(tester.getCenter(bar),
            kind: PointerDeviceKind.mouse);
        counter
          ..reset()
          ..counting = true;
        for (final (step, moves) in [(3.0, 20), (-3.0, 20)]) {
          for (var i = 0; i < moves; i++) {
            await gesture.moveBy(Offset(step, 0));
            await tester.pump(const Duration(milliseconds: 16));
          }
        }
        await tester.pump(const Duration(milliseconds: 40));
        counter.counting = false;
        final cost = counter.total;
        final shown = counter.calls['project_reference_stage_disarm'] ?? 0;
        final written = counter.calls['staged:layer_reference_set_span'] ?? 0;
        // ignore: avoid_print
        print('BAR DRAG COST, $others others: $cost calls\n'
            '${counter.ranking()}');
        expect(written, greaterThan(0), reason: counter.ranking());
        expect(shown, greaterThan(written),
            reason: 'back where it started, the bar still shows the last move');
        expect(counter.calls['layer_reference_set_span'] ?? 0, 0,
            reason: 'the document learns once, on release');
        await gesture.up();
        await tester.pump();
        expect(layer.getInfo().inFrame, was);
        return cost;
      }

      final few = await costOfDrag(1);
      final many = await costOfDrag(30);
      expect(many, lessThanOrEqualTo(few + 8),
          reason: 'a bar drag asked more with more layers');
      expect(few, lessThan(260));
    });

    testWidgets('a drag shared by many layers writes once and stays in step',
        (tester) async {
      tester.view.physicalSize = const Size(1280, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      Future<int> cost(int count) async {
        final p = freshProject();
        final comp = p.state.project!.newComposition(name: 'Scene');
        p.uiState.setSelectedComp(comp);
        final layers = [for (var i = 0; i < count; i++) comp.addSolidLayer()];
        for (final layer in layers) {
          layer.setTransform(
              prop: BridgeTransformProp.opacity,
              value: const BridgeScalar.static_(20));
        }
        final shown = layers.last;
        await tester.pumpWidget(const SizedBox());
        await tester.pumpWidget(hostPanel(
          state: p.state,
          uiState: p.uiState,
          size: const Size(1280, 600),
          child: const TimelinePanelFrb(),
        ));
        await tester.pump();
        await tester.tap(
            find.byKey(ValueKey<String>('tl-twirl-${shown.internallayerId}')));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Transform'));
        await tester.pumpAndSettle();
        p.uiState.setSelection(layers.reversed.toList());
        await tester.pumpAndSettle();

        final gesture = await tester.startGesture(
            tester.getCenter(find.byKey(const ValueKey('tl-tf-opacity'))));
        await gesture.moveBy(const Offset(4, 0));
        await tester.pump(const Duration(milliseconds: 60));
        counter
          ..reset()
          ..counting = true;
        for (var i = 0; i < 10; i++) {
          await gesture.moveBy(const Offset(3, 0));
          await tester.pump(const Duration(milliseconds: 60));
        }
        counter.counting = false;
        final calls = counter.total;
        final before = comp.documentRevision();
        await gesture.up();
        await tester.pumpAndSettle();
        final now = [
          for (final layer in layers)
            (layer.getTransform().opacity as BridgeScalar_Static).field0
        ];
        expect(now.toSet(), hasLength(1));
        expect(now.first, greaterThan(20));
        expect(comp.documentRevision(), isNot(before));
        return calls;
      }

      final one = await cost(1), many = await cost(50);
      expect((many - one) / 49, lessThan(24), reason: counter.ranking());
    });

    /// **An edit's follow-on is one wave** (WP-5, ui-performance §4.5).
    ///
    /// A committed op moves the document revision, and every mounted panel
    /// used to answer that by re-asking its own questions **one layer at a
    /// time**: the Viewer walked every layer for its footage list, the
    /// Timeline read every layer's graph, source and volume for its bar
    /// bounds, and the comp-tab strip re-read the settings of every
    /// composition in the project. On the owner's project one switch click
    /// cost 306 crossings and 96 ms of engine time.
    ///
    /// What this pins is the shape rather than the number: one model read for
    /// the revision, and **no per-layer walk from any mounted panel**. The
    /// facts those walks went for ride in the read model now, so a walk
    /// coming back is a count that should be zero and is not.
    testWidgets('an edit refreshes the model once and walks no layer',
        (tester) async {
      final p = freshProject();
      final inner = p.state.project!.newComposition(name: 'Inner');
      inner.addSolidLayer();
      final comp = p.state.project!.newComposition(name: 'Scene');
      // A mixed stack, because each kind was a different walk: a solid asked
      // for its definition, a precomp for its comp's size and its length, and
      // any layer at all for its graph.
      for (var i = 0; i < 5; i++) {
        comp.addSolidLayer();
        comp.addPrecompLayer(comp: inner);
      }
      final layers = comp.getLayers();
      p.uiState.setSelectedComp(comp);
      p.uiState.model.refresh();

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 900),
        child: const Column(children: [
          SizedBox(height: 420, child: ViewerPanelFrb()),
          Expanded(child: TimelinePanelFrb()),
        ]),
      ));
      await settleFrb(tester, minRounds: 8);

      counter
        ..reset()
        ..counting = true;
      // Exactly what a click on a switch cell does: the op, the committing
      // panel's own refresh, and — a turn later — the engine's own report of
      // the same change, which is the second half of the wave.
      layers.first.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      p.uiState.model.refresh();
      p.state.handleChange(ScopedChange(
        project: p.state.project!,
        item: ItemReference.composition(comp),
        layer: layers.first,
        items: false,
        local: true,
      ));
      await tester.pump();
      await settleFrb(tester, minRounds: 4, maxRounds: 8);
      counter.counting = false;

      // ignore: avoid_print
      print('EDIT FOLLOW-ON COST ${counter.total} calls\n${counter.ranking()}');
      expect(
        counter.calls['composition_reference_get_model'] ?? 0,
        lessThanOrEqualTo(1),
        reason: 'the read model was re-read twice for one revision:\n'
            '${counter.ranking()}',
      );
      for (final walk in [
        'layer_reference_get_source_item',
        'layer_reference_get_graph',
        'layer_reference_get_volume_db',
      ]) {
        expect(
          counter.calls[walk] ?? 0,
          0,
          reason: '$walk was asked per layer behind one edit '
              '(${layers.length} layers mounted):\n${counter.ranking()}',
        );
      }
      // The Viewer asks its comp two questions when an edit lands — its
      // settings and its pixel size — and nothing asks per *item*: the
      // comp-tab strip's cached walk holds, because a layer edit cannot add,
      // remove or rename a composition.
      expect(
        counter.calls['composition_reference_get_settings'] ?? 0,
        lessThanOrEqualTo(2),
        reason: 'the settings of every comp in the project were re-read:\n'
            '${counter.ranking()}',
      );
    });

    testWidgets('the driver levels cost one call for each frame shown',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer().addEffect(name: 'glow');
      final layer = comp.getLayers().single;
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: const EffectControlsPanelFrb(),
      ));
      await settleFrb(tester);

      Future<void> scrubTo(int frame) async {
        counter
          ..reset()
          ..counting = true;
        p.uiState.playheadFrame.value = frame;
        await tester.pump();
        await settleFrb(tester);
        counter.counting = false;
      }

      await scrubTo(3);
      expect(counter.calls['driver_levels'] ?? 0, 0,
          reason: counter.ranking());

      for (final name in ['oscillator', 'audio_level', 'wiggle']) {
        layer.addEffect(name: name);
      }
      p.uiState.model.refresh();
      await settleFrb(tester);
      await scrubTo(4);
      expect(counter.calls['driver_levels'], 1, reason: counter.ranking());
      expect(counter.calls['layer_reference_get_graph'] ?? 0, 0,
          reason: counter.ranking());
      expect(counter.calls['layer_reference_get_graph_drivers'] ?? 0, 0,
          reason: counter.ranking());
    });
  }, skip: !engineAvailable);
}
