// What the Graph panel *does* — the gestures, and what each one commits.
//
// Every document operation here is genuine (see frb_test_support.dart), so a
// claim about "one undo step" is a claim about the real journal rather than
// about a mock.
//
// The two rules these tests exist to hold:
//
//  * **one gesture, one undo step** — wiring a driver into a parameter, or
//    deleting a wired box, comes back whole with a single undo; and
//  * **the panel declines what it can decline itself** — a drop between two
//    sockets of different types never reaches the engine, because both types
//    are in the read model already (docs/17, "The layer graph").

import 'dart:io';

import 'package:flutter/gestures.dart'
    show PointerDeviceKind, kDoubleTapMinTime, kSecondaryMouseButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/text_animator_rows_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart'
    show cutSelectionFrb, duplicateSelectionFrb;
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/dropper.dart' show DropperSample;
import 'package:lumit_flutter/state/effect_target.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/src/rust/api/comp_graph.dart' show BridgeInputKind;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  group('Graph panel (frb)', () {
    ({
      LumitState state,
      LumitUiState uiState,
      LayerReference layer,
      CompositionReference comp,
    }) withBlur({bool open = true, String effect = 'blur'}) {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      final layer = comp.getLayers().single;
      layer.addEffect(name: effect);
      // Twirled open from outside, so a test can reach a parameter socket
      // nobody has wired yet.
      if (open) {
        final graph = layer.getGraph();
        final blur = graph.nodes.firstWhere((n) => n.matchName == effect).node;
        layer.setGraph(
          drivers: layer.getGraphDrivers(),
          wiring: BridgeGraphWiring(
            edges: graph.wiring.edges,
            layout: graph.wiring.layout,
            exposed: [...graph.wiring.exposed, blur],
            groups: graph.wiring.groups,
            outUnwired: false,
          ),
        );
      }
      p.uiState.selectedLayer.value = layer;
      p.uiState.model.refresh();
      return (state: p.state, uiState: p.uiState, layer: layer, comp: comp);
    }

    UuidValue seedDriver(LayerReference layer, String name, Offset at) {
      final made = layer.newDriver(name: name);
      final id = made.id();
      final graph = layer.getGraph();
      layer.setGraph(
        drivers: [...layer.getGraphDrivers(), made],
        wiring: BridgeGraphWiring(
          edges: graph.wiring.edges,
          layout: [
            ...graph.wiring.layout,
            BridgeNodePosition(
                node: BridgeNodeRef.driver(id), x: at.dx, y: at.dy),
          ],
          exposed: graph.wiring.exposed,
          groups: graph.wiring.groups,
          outUnwired: false,
        ),
      );
      return id;
    }

    Future<void> mount(WidgetTester tester, dynamic p,
        {List<BridgeEffectInfo> Function()? drivers,
        List<BridgePresetInfo> Function()? groups,
        String? Function()? groupLibrary}) async {
      const size = Size(1400, 700);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: GraphPanelFrb(
          driversLister: drivers,
          groupsLister: groups,
          groupLibrary: groupLibrary,
        ),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: size,
      ));
      await tester.pump();
    }

    Finder socket(String node, String port) =>
        find.byKey(ValueKey<String>('graph-socket-$node-$port'));

    String effectKey(LayerReference layer) => graphNodeKey(
        layer.getGraph().nodes.firstWhere((n) => n.matchName == 'blur').node);

    testWidgets('a text layer\'s Source box shows its animators\' sockets',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      final text = comp.addTextLayer();
      final document = text.getText()!;
      text.setText(
        document: document.copyWith(animators: [
          animatorWith(
            freshTextAnimator('Animator 1'),
            selector: selectorWithKind(
                freshSelector(), BridgeSelectorKind.proximity),
            axes: const [
              BridgeAnimatorAxis(tag: 'wght', value: BridgeScalar.static_(700)),
            ],
          ),
        ]),
      );
      p.uiState.selectedLayer.value = text;
      p.uiState.model.refresh();
      await mount(tester, p);
      const source = 'source';
      expect(socket(source, 'text.0.radius'), findsOneWidget);
      expect(socket(source, 'text.0.axis.wght'), findsOneWidget);
    });

    testWidgets('exposure shows the parameter sockets, and is one op',
        (tester) async {
      final p = withBlur(open: false);
      await mount(tester, p);
      final key = effectKey(p.layer);

      expect(socket(key, 'radius'), findsNothing);
      expect(p.layer.getGraph().wiring.exposed, isEmpty);
      await tester.tap(find.byKey(ValueKey<String>('graph-twirl-$key')));
      await tester.pump();

      expect(socket(key, 'radius'), findsOneWidget);
      expect(p.layer.getGraph().wiring.exposed, hasLength(1));

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getGraph().wiring.exposed, isEmpty,
          reason: 'one gesture, one undo step');
    });

    testWidgets('a clip driver stays with both halves and never reaches a neighbour',
        (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newComposition(name: 'Scene');
      final path = File('../web/src/assets/projects/stack.mp4').absolute.path;
      comp.addFootageLayer(footage: project.importFootage(path: path));
      final row = comp.getLayers().single;
      row.cutClipAt(frame: 80);
      final clip = row.getClips().first.id;
      row.addClipEffect(clip: clip, name: 'blur');
      final ui = p.uiState;
      ui.setSelectedComp(comp);
      ui.model.refresh();
      ui.selectTimelineClip(row, clip);
      final target = ui.graphLayer!;
      expect(target.graphClip, clip);
      final blur = target.getGraph().nodes.firstWhere((n) => n.matchName == 'blur');
      target.setGraph(drivers: [], wiring: BridgeGraphWiring(
          edges: [], layout: [], groups: [], exposed: [blur.node], outUnwired: false));
      final driver = seedDriver(target, 'wiggle', const Offset(30, 300));
      await mount(tester, p);
      final from = tester.getCenter(socket('driver:$driver', 'value'));
      await tester.dragFrom(from, tester.getCenter(socket(effectKey(target), 'radius')) - from);
      await tester.pump();
      expect(target.getGraph().wiring.edges, hasLength(1));
      expect(row.getGraphDrivers(), isEmpty);
      final source = row.getClipEffects(clip: clip, onCompClock: true).single.id();
      final copied = row.copyEffects(effects: [source]);
      final neighbour = row.forGraph(row.getClips().last.id);
      neighbour.pasteEffects(text: copied, atFrame: 85);
      expect(neighbour.getGraph().wiring.edges, hasLength(1));
      expect(neighbour.getGraphDrivers().single.id(), isNot(driver));
      project.undo();
      expect(neighbour.getGraphDrivers(), isEmpty);
      final saved = row.savePreset(name: 'Wired blur', only: source);
      row.loadPreset(text: saved, clip: neighbour.graphClip);
      expect(neighbour.getGraph().wiring.edges, hasLength(1));
      project.undo();
      row.duplicateClipEffects(clip: clip, effects: [source]);
      expect(target.getGraph().wiring.edges, hasLength(2));
      expect(target.getGraphDrivers(), hasLength(2));
      project.undo();
      expect(target.getGraphDrivers().single.id(), driver);
      row.cutClipAt(frame: 40);
      ui.model.refresh();
      await tester.pump();
      final parts = row.getClips();
      final sources = <UuidValue>{};
      for (final part in parts.take(2)) {
        ui.selectTimelineClip(row, part.id);
        await tester.pump();
        final half = ui.graphLayer!;
        final id = half.getGraphDrivers().single.id();
        sources.add(id);
        expect(half.getGraph().wiring.edges.single.from,
            BridgeOutputRef.driver(node: id, port: 'value'));
        expect(socket(effectKey(half), 'radius'), findsOneWidget);
      }
      expect(sources, hasLength(2));
      ui.selectTimelineClip(row, parts.last.id);
      await tester.pump();
      expect(ui.graphLayer!.getGraphDrivers(), isEmpty);
      expect(row.getEffects(), isEmpty);
      project.undo();
      ui.model.refresh();
      expect(target.getGraphDrivers().single.id(), driver);
      final partial = target.promoteNodeGroup(nodes: [blur.node], name: 'External');
      final exposed = partial.getNodeGraph().wiring;
      expect(exposed.inputs.map((i) => i.input.kind),
          [BridgeInputKind.picture, BridgeInputKind.number]);
      expect(exposed.edges.any((e) => e.toPort == 'radius'), isTrue);
      project.undo();
      final promoted = target.promoteNodeGroup(
        name: 'Glow',
        nodes: [blur.node, BridgeNodeRef.driver(driver)],
      );
      expect(promoted.getNodeGraph().wiring.edges, hasLength(3));
      expect(promoted.getNodeGraphInstances(), hasLength(2));
      expect(target.getGraphDrivers().single.id(), driver);
      for (final owner in [row, neighbour]) {
        owner.insertNodeGraph(graph: promoted);
        final effect = owner.getEffects().single.id();
        final independent = comp.makeGraphIndependent(layer: owner, effect: effect);
        expect(independent, isNot(promoted));
        expect(owner.getEffects().single.getInfo().nodeGraphComp, independent.internalid);
        project.undo();
        expect(owner.getEffects().single.getInfo().nodeGraphComp, promoted.internalid);
        final ids = comp.expandGraphInstance(layer: owner, effect: effect,
            grouped: true, x: 150, y: 120);
        expect(ids, hasLength(2));
        final local = owner.getGraph().wiring;
        expect(local.groups.single.members, hasLength(2));
        expect(local.edges.single.from, BridgeOutputRef.driver(
            node: owner.getGraphDrivers().single.id(), port: 'value'));
        expect(owner.getEffects().single.getInfo().name, 'blur');
        expect(target.getGraphDrivers().single.id(), driver);
        project.undo();
        expect(owner.getEffects().single.id(), effect);
        project.undo();
        expect(owner.getEffects(), isEmpty);
      }
    });

    testWidgets('the panel can go away while a box is held', (tester) async {
      for (final moves in [false, true]) {
        final p = withBlur();
        await mount(tester, p);
        final box = find.byKey(
            ValueKey<String>('graph-node-header-${effectKey(p.layer)}'));
        final press = await tester.startGesture(tester.getCenter(box));
        await tester.pump();
        if (moves) await press.moveBy(const Offset(40, 0));
        await tester.pumpWidget(const SizedBox());
        if (moves) await press.moveBy(const Offset(40, 0));
        await press.up();
        expect(tester.takeException(), isNull);
        await tester.pump(const Duration(seconds: 1));
      }
    });

    testWidgets('a colour can be picked once the panel has gone',
        (tester) async {
      final p = withBlur(effect: 'fill');
      p.uiState
        ..setSelectedComp(p.comp)
        ..selectedLayer.value = p.layer;
      await mount(tester, p);
      final pick = find.byWidgetPredicate((w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('dropper-fx-'));
      await tester.tap(pick.first);
      await tester.pump(const Duration(milliseconds: 500));
      final arm = p.uiState.dropper.value!;
      await tester.pumpWidget(const SizedBox());
      const sample = DropperSample(
          r: 0.6, g: 0.5, b: 0.4, depth: 0, x: 0, y: 0, region: 1);
      List<BridgeEffectValue?> held() => [
            for (final v in p.layer.getEffects().single.getInfo().values)
              v.value,
          ];
      final before = held();
      arm
        ..onPreview!(sample)
        ..onPick(sample);
      expect(tester.takeException(), isNull);
      expect(held(), isNot(before));
    });

    testWidgets('dragging a driver output onto a parameter wires it, once',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(30, 300));
      await mount(tester, p);
      final key = effectKey(p.layer);

      final from = tester.getCenter(socket('driver:$wiggle', 'value'));
      final to = tester.getCenter(socket(key, 'radius'));
      await tester.dragFrom(from, to - from);
      await tester.pump();

      final edges = p.layer.getGraph().wiring.edges;
      expect(edges, hasLength(1));
      expect(edges.single.from,
          BridgeOutputRef.driver(node: wiggle, port: 'value'));

      // One undo takes the wire off and leaves the driver — the exposure and
      // the wire were two gestures, so they are two steps.
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getGraph().wiring.edges, isEmpty);
      expect(p.layer.getGraphDrivers(), hasLength(1));
    });

    /// **N5, first half — a wire that is already there could not be taken off**
    /// (owner, desk test). Pressing a wired input used to start a *second* wire
    /// out of it, which no drop could accept, so the only way to unplug was to
    /// click the socket dead on without moving a pixel. A press on a wired
    /// input now takes hold of the wire itself, by its far end.
    testWidgets('a wire pulled off its input and dropped on nothing goes',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(30, 300));
      await mount(tester, p);
      final key = effectKey(p.layer);

      var from = tester.getCenter(socket('driver:$wiggle', 'value'));
      final radius = tester.getCenter(socket(key, 'radius'));
      await tester.dragFrom(from, radius - from);
      await tester.pump();
      expect(p.layer.getGraph().wiring.edges, hasLength(1));

      await tester.dragFrom(radius, const Offset(0, 220));
      await tester.pump();
      expect(p.layer.getGraph().wiring.edges, isEmpty);
      expect(find.byKey(const ValueKey<String>('fx-console-bar')), findsNothing,
          reason: 'a wire being taken off is not a wire looking for a node');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getGraph().wiring.edges, hasLength(1));
    });

    /// The engine would refuse this, and its refusal is the backstop. The
    /// panel's own job is to decline it *first*, from the two port types it is
    /// already holding — so the gesture costs nothing at all.
    testWidgets('a drop between two different types is declined here',
        (tester) async {
      final p = withBlur();
      final cycle = seedDriver(p.layer, 'colour_cycle', const Offset(30, 300));
      await mount(tester, p);
      final key = effectKey(p.layer);

      final from = tester.getCenter(socket('driver:$cycle', 'colour'));
      final to = tester.getCenter(socket(key, 'radius'));
      await tester.dragFrom(from, to - from);
      await tester.pump();

      expect(p.layer.getGraph().wiring.edges, isEmpty,
          reason: 'a colour does not fit a number, and nothing was committed');
    });

    /// **P0 — Delete with a node picked deleted the layer** (owner, desk
    /// test). The canvas answered the key through the focus tree, but the
    /// shell answers Delete on the hardware keyboard, which runs *before* the
    /// focus tree and swallows the key: the picked box was never asked about,
    /// and the layer under it went instead. The panel claims Delete now, and
    /// the shell stands down when the claim says yes.
    testWidgets(
        'a picked box claims Delete rather than leaving it to the shell',
        (tester) async {
      final p = withBlur();
      await mount(tester, p);
      p.uiState.activePane.value = Panel.graph.pane();

      expect(p.uiState.deleteClaim, isNotNull,
          reason: 'the panel claims Delete while it is mounted');
      expect(p.uiState.deleteClaim!(), isFalse,
          reason: 'with nothing picked the key is not this panel\'s, and the '
              'shell goes on to the selected layer as it always did');

      final key = effectKey(p.layer);
      await tester.tapAt(
          tester.getCenter(find.byKey(ValueKey<String>('graph-node-$key'))));
      await tester.pump();

      expect(p.uiState.deleteClaim!(), isTrue,
          reason: 'a picked box is what Delete is about here');
      await tester.pump();
      expect(p.layer.getEffects(), isEmpty,
          reason: 'and the box is the thing '
              'that went — not the layer it was drawn for');
    });

    testWidgets('a picked driver keeps Cut and Duplicate off its layer',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(40, 300));
      p.uiState.setSelectedComp(p.comp);
      p.uiState.setSelection([p.layer]);
      p.uiState.model.refresh();
      await mount(tester, p);
      await tester.tap(
          find.byKey(ValueKey<String>('graph-node-header-driver:$wiggle')));
      await tester.pump(const Duration(seconds: 1));
      p.uiState.activePane.value = Panel.graph.pane();
      expect(duplicateSelectionFrb(p.state, p.uiState), isFalse);
      cutSelectionFrb(p.state, p.uiState);
      p.uiState.model.refresh();
      expect(p.uiState.model.layers, hasLength(1));
    });

    testWidgets('deleting a wired driver takes its wire with it, in one step',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(30, 300));
      await mount(tester, p);
      final key = effectKey(p.layer);
      final from = tester.getCenter(socket('driver:$wiggle', 'value'));
      final to = tester.getCenter(socket(key, 'radius'));
      await tester.dragFrom(from, to - from);
      await tester.pump();
      expect(p.layer.getGraph().wiring.edges, hasLength(1));

      await tester.tapAt(tester.getCenter(
          find.byKey(ValueKey<String>('graph-node-driver:$wiggle'))));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();

      expect(p.layer.getGraphDrivers(), isEmpty);
      expect(p.layer.getGraph().wiring.edges, isEmpty);

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getGraphDrivers(), hasLength(1));
      expect(p.layer.getGraph().wiring.edges, hasLength(1),
          reason: 'the box and its wire went together, so they come back '
              'together — one undo step');
    });

    /// **The box and its wire arrive in one commit** (docs/impl/node-graph.md
    /// §3), which is what makes the whole gesture one undo step. The ports come
    /// off the catalogue entry, so the socket is known before the node is in
    /// the document and there is nothing left to do in a second op.
    testWidgets('the added driver and its auto-wire are one undo step',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(30, 300));
      await mount(tester, p);

      await tester.dragFrom(tester.getCenter(socket('driver:$wiggle', 'value')),
          const Offset(220, 60));
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-Smooth')));
      await tester.pump();
      expect(p.layer.getGraphDrivers(), hasLength(2));
      expect(p.layer.getGraph().wiring.edges, hasLength(1));

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getGraphDrivers(), hasLength(1),
          reason: 'one undo takes the new box away');
      expect(p.layer.getGraph().wiring.edges, isEmpty,
          reason: 'and the wire with it — the two were one commit');
    });

    /// **Ctrl+Space is the graph's one add surface**: with the panel
    /// focused, the shell's console stands down and this one offers the
    /// effects beside the drivers — a chosen effect joins the stack, so its
    /// box lands on the chain.
    testWidgets('the console adds an effect to the chain', (tester) async {
      final p = withBlur();
      await mount(tester, p);

      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.consoleClaim!(), isTrue);
      await tester.pump();
      expect(
          find.byKey(const ValueKey<String>('fx-console-bar')), findsOneWidget);

      // Reach the row the way a hand does, by typing: the effects list after
      // the driver family, past the list's fold.
      await tester.enterText(
          find.byKey(const ValueKey('fx-console-query')), 'exposure');
      await tester.pump();
      await tester.tap(
          find.byKey(const ValueKey<String>('fx-console-item-Exposure')));
      await tester.pump();

      expect([for (final e in p.layer.getEffects()) e.getInfo().name],
          ['blur', 'exposure'],
          reason: 'the chosen effect joined the stack, which is the chain');
    });

    /// **The stack view can never lie**. The graph's image chain
    /// is derived from the effect list, so reordering the stack — in the
    /// Effect controls panel, in the Timeline, anywhere — moves the boxes.
    testWidgets('a reorder in the stack view moves the boxes', (tester) async {
      final p = withBlur();
      p.layer.addEffect(name: 'exposure');
      p.uiState.model.refresh();
      await tester.pump();
      await mount(tester, p);

      Iterable<String> chain() => p.layer
          .getGraph()
          .nodes
          .where((n) => n.matchName.isNotEmpty)
          .map((n) => n.matchName);
      expect(chain(), ['blur', 'exposure']);

      final blurBefore = tester.getRect(
          find.byKey(ValueKey<String>('graph-node-${effectKey(p.layer)}')));

      final stack = p.layer.getEffects();
      p.layer.reorderEffect(effect: stack.first, newIndex: 1);
      p.uiState.model.refresh();
      await tester.pump();

      expect(chain(), ['exposure', 'blur']);
      final blurAfter = tester.getRect(
          find.byKey(ValueKey<String>('graph-node-${effectKey(p.layer)}')));
      expect(blurAfter.left, greaterThan(blurBefore.left),
          reason: 'the blur is second in the list now, so second along the '
              'chain — the graph has no second opinion about the order');
    });

    /// Bypass is the existing `enabled` flag on both kinds of box; the border
    /// is dashed either way, and the op is the one that kind already had.
    testWidgets('the enable tick bypasses an effect and a driver alike',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(30, 300));
      await mount(tester, p);
      final key = effectKey(p.layer);

      await tester.tap(find.byKey(ValueKey<String>('graph-enable-$key')));
      await tester.pump();
      expect(p.layer.getEffects().single.enabled(), isFalse);

      await tester
          .tap(find.byKey(ValueKey<String>('graph-enable-driver:$wiggle')));
      await tester.pump();
      expect(p.layer.getGraphDrivers().single.enabled(), isFalse);

      // A driver draws every socket it has whatever its exposure says, so it
      // carries the tick and no twirl — a control that answered nothing would
      // be worse than none.
      expect(find.byKey(ValueKey<String>('graph-twirl-$key')), findsOneWidget);
      expect(find.byKey(ValueKey<String>('graph-twirl-driver:$wiggle')),
          findsNothing);
    });

    /// A box's position is document data: it persists, it travels, and a drag
    /// stages it and commits once. The magnet is on by default
    /// (2026-08-30 board), so what commits is the dot grid's nearest pitch.
    testWidgets('dragging a box commits its position once, on the grid',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(30, 300));
      await mount(tester, p);

      final box = find.byKey(ValueKey<String>('graph-node-driver:$wiggle'));
      await tester.dragFrom(tester.getCenter(box), const Offset(40, 20));
      await tester.pump();

      BridgeNodePosition placed() => p.layer
          .getGraph()
          .wiring
          .layout
          .firstWhere((l) => l.node == BridgeNodeRef.driver(wiggle));
      expect(placed().x, 80, reason: 'snapped to the dot grid');
      expect(placed().y, 320);

      await tester.tap(find.byKey(const ValueKey('graph-snap')));
      await tester.pump();
      await tester.dragFrom(
          tester.getCenter(box), const Offset(-13, -7));
      await tester.pump();
      expect(placed().x, 67, reason: 'off means off — no snapping');
      expect(placed().y, 313);
    });

    testWidgets('dragging a box edge commits its width', (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(40, 300));
      await mount(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-snap')));
      await tester.pump();

      final box = find.byKey(ValueKey<String>('graph-node-driver:$wiggle'));
      final start = tester.getRect(box);
      BridgeNodePosition placed() => p.layer
          .getGraph()
          .wiring
          .layout
          .firstWhere((l) => l.node == BridgeNodeRef.driver(wiggle));

      await tester.dragFrom(
          Offset(start.right - 1, start.top + 6), const Offset(60, 0));
      await tester.pump();
      expect(placed().width, closeTo(start.width - 2 + 60, 1.5));
      expect(placed().x, 40, reason: 'the left edge stays');

      final wider = tester.getRect(box);
      await tester.dragFrom(
          Offset(wider.left + 1, wider.top + 6), const Offset(-30, 0));
      await tester.pump();
      expect(placed().width, closeTo(start.width - 2 + 90, 1.5));
      expect(placed().x, closeTo(10, 1.5), reason: 'the right edge stays');
    });

    testWidgets('M bypasses the picked box and M again restores it',
        (tester) async {
      final p = withBlur();
      await mount(tester, p);
      final key = effectKey(p.layer);

      await tester.tap(find.byKey(ValueKey<String>('graph-node-$key')));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.keyM);
      await tester.pump();
      expect(p.layer.getEffects().single.enabled(), isFalse);

      await tester.sendKeyEvent(LogicalKeyboardKey.keyM);
      await tester.pump();
      expect(p.layer.getEffects().single.enabled(), isTrue);
    });

    /// **N7 — a box dropped on a wire falls into it.** The wire splits: what
    /// fed the consumer now feeds the box, and the box feeds the consumer. One
    /// `setGraph`, so one undo step, like every other gesture on this canvas.
    testWidgets('an unwired box dropped on a wire is inserted into it',
        (tester) async {
      final p = withBlur();
      final first = seedDriver(p.layer, 'wiggle', const Offset(30, 300));
      final spare = seedDriver(p.layer, 'wiggle', const Offset(30, 460));
      await mount(tester, p);
      final key = effectKey(p.layer);

      final out = tester.getCenter(socket('driver:$first', 'value'));
      final radius = tester.getCenter(socket(key, 'radius'));
      await tester.dragFrom(out, radius - out);
      await tester.pump();
      expect(p.layer.getGraph().wiring.edges, hasLength(1));

      // The cubic's handles run horizontally out of each socket by the same
      // reach, so the point halfway along it is the midpoint of the two ends.
      final middle = (tester.getCenter(socket('driver:$first', 'value')) +
              tester.getCenter(socket(key, 'radius'))) /
          2;
      final box = find.byKey(ValueKey<String>('graph-node-driver:$spare'));
      final grab = tester.getCenter(box);
      await tester.dragFrom(grab, middle - grab);
      await tester.pump();

      final edges = p.layer.getGraph().wiring.edges;
      expect(edges, hasLength(2));
      final blur = p.layer
          .getGraph()
          .nodes
          .firstWhere((n) => n.matchName == 'blur')
          .node;
      expect(
        edges.any((e) =>
            e.from == BridgeOutputRef.driver(node: first, port: 'value') &&
            e.to ==
                BridgeInputRef.param(
                    node: BridgeNodeRef.driver(spare), port: 'amount')),
        isTrue,
        reason: 'what fed the parameter now feeds the box',
      );
      expect(
        edges.any((e) =>
            e.from == BridgeOutputRef.driver(node: spare, port: 'value') &&
            e.to == BridgeInputRef.param(node: blur, port: 'radius')),
        isTrue,
        reason: 'and the box feeds the parameter',
      );

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getGraph().wiring.edges, hasLength(1),
          reason: 'one gesture, one undo step');
    });

    /// **A box is renamed by double-clicking its name** (owner, desk test).
    /// Both kinds commit the way their bypass does — a driver through
    /// `setGraph`, a stack effect through the staged `setEffects` — so each is
    /// one op and one undo step, and no call was added to the bridge for it:
    /// `set_custom_name` is already on the instance handle both lists hand out.
    Future<void> doubleTapName(WidgetTester tester, String key) async {
      final name = find.byKey(ValueKey<String>('graph-node-name-$key'));
      await tester.tap(name);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(name);
      await tester.pumpAndSettle();
    }

    Future<void> renameBox(WidgetTester tester, String key, String to) async {
      await doubleTapName(tester, key);
      final field = find.byKey(ValueKey<String>('graph-node-rename-$key'));
      expect(field, findsOneWidget, reason: 'the double-click opened it');
      await tester.enterText(field, to);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
    }

    String? customNameOf(LayerReference layer, String key) => layer
        .getGraph()
        .nodes
        .firstWhere((n) => graphNodeKey(n.node) == key)
        .customName;

    testWidgets('Backspace in a box name leaves the box alone',
        (tester) async {
      final p = withBlur();
      await mount(tester, p);
      final key = effectKey(p.layer);
      await doubleTapName(tester, key);
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pumpAndSettle();
      expect(p.layer.getEffects(), hasLength(1));
      expect(find.byKey(ValueKey<String>('graph-node-rename-$key')),
          findsOneWidget);
    });

    testWidgets('renaming an effect box round-trips in one undo',
        (tester) async {
      final p = withBlur();
      await mount(tester, p);
      final key = effectKey(p.layer);

      await renameBox(tester, key, 'Soften the sign');
      expect(customNameOf(p.layer, key), 'Soften the sign');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(customNameOf(p.layer, key), isNull,
          reason: 'one gesture, one undo step');
    });

    // -------------------------------------------------------------------
    // **The pick is a set**. Delete, Bypass and Expose were singular because
    // the selection was, not because any of them is singular by nature — and
    // `Ctrl+A` had nothing here to mean.
    //
    // The pick is read through `selectedEffects`, which is where the graph
    // publishes it: the box and the Effect controls heading are one
    // selection, so what the canvas has picked is exactly what that list says.
    // -------------------------------------------------------------------

    /// A layer with two effect boxes between Source and Layer out, in a comp
    /// the shell has fronted — so the read model holds the layer and things
    /// derived from the pick (the Viewer's chip) can be read off it.
    ({LumitState state, LumitUiState uiState, LayerReference layer})
        withTwoEffects() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      comp.addSolidLayer();
      final layer = comp.getLayers().single;
      layer.addEffect(name: 'blur');
      layer.addEffect(name: 'exposure');
      p.uiState.selectedLayer.value = layer;
      p.uiState.model.refresh();
      return (state: p.state, uiState: p.uiState, layer: layer);
    }

    List<UuidValue> stackIds(LayerReference layer) =>
        [for (final e in layer.getEffects()) e.id()];

    Finder boxOf(LayerReference layer, int i) =>
        find.byKey(ValueKey<String>('graph-node-effect:${stackIds(layer)[i]}'));

    Future<void> clickBox(WidgetTester tester, Finder box,
        {LogicalKeyboardKey? held}) async {
      if (held != null) await tester.sendKeyDownEvent(held);
      await tester.tapAt(tester.getTopLeft(box) + const Offset(80, 10));
      if (held != null) await tester.sendKeyUpEvent(held);
      // Past the name's double-click window, which renames.
      await tester.pump(const Duration(milliseconds: 500));
    }

    testWidgets('a click replaces the pick and Ctrl-click toggles it',
        (tester) async {
      final p = withTwoEffects();
      await mount(tester, p);
      final ids = stackIds(p.layer);

      await clickBox(tester, boxOf(p.layer, 0));
      expect(p.uiState.selectedEffects.value, [ids[0]]);

      await clickBox(tester, boxOf(p.layer, 1),
          held: LogicalKeyboardKey.controlLeft);
      expect(p.uiState.selectedEffects.value, ids,
          reason: 'Ctrl added the second, in stack order');

      await clickBox(tester, boxOf(p.layer, 0),
          held: LogicalKeyboardKey.controlLeft);
      expect(p.uiState.selectedEffects.value, [ids[1]],
          reason: 'and a second Ctrl-click on a picked box takes it out again');

      await clickBox(tester, boxOf(p.layer, 1),
          held: LogicalKeyboardKey.shiftLeft);
      expect(p.uiState.selectedEffects.value, [ids[1]]);
      await clickBox(tester, boxOf(p.layer, 0),
          held: LogicalKeyboardKey.shiftLeft);
      expect(p.uiState.selectedEffects.value, ids, reason: 'Shift adds');
      await clickBox(tester, boxOf(p.layer, 0));
      expect(p.uiState.selectedEffects.value, [ids[0]]);
    });

    testWidgets('a marquee selects overlapping nodes during the drag',
        (tester) async {
      final p = withTwoEffects();
      await mount(tester, p);
      final ids = stackIds(p.layer);

      final first = tester.getRect(boxOf(p.layer, 0));
      final second = tester.getRect(boxOf(p.layer, 1));
      final band = first.expandToInclude(second).inflate(8);
      // The corner it starts from is the gap between Source and the first
      // effect: empty canvas, which is what makes this a band and not a drag.
      final drag = await tester.startGesture(band.topLeft);
      await drag.moveTo(second.center);
      await tester.pump();
      expect(p.uiState.selectedEffects.value, ids);
      await drag.moveTo(first.center);
      await tester.pump();
      expect(p.uiState.selectedEffects.value, [ids.first]);
      await drag.moveTo(second.center);
      await drag.up();
      await tester.pumpAndSettle();
      expect(p.uiState.selectedEffects.value, ids);
      expect(find.byKey(const ValueKey('graph-marquee')), findsNothing,
          reason: 'the band goes when it is let go of');
    });

    /// **Deleting several boxes is one undo step.** Each effect leaves by the
    /// stack's own op, so without a group a pick of two would take two undos
    /// to bring back — and the second one would be the gesture before it.
    testWidgets('Delete takes the whole pick, and one undo brings it back',
        (tester) async {
      final p = withTwoEffects();
      await mount(tester, p);
      expect(p.layer.getEffects(), hasLength(2));

      await clickBox(tester, boxOf(p.layer, 0));
      await clickBox(tester, boxOf(p.layer, 1),
          held: LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(p.layer.getEffects(), isEmpty);

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getEffects(), hasLength(2),
          reason: 'one gesture, one undo step');
    });

    // --- The image chain's own wires ---------------------------------------
    //
    // The chain is the effect list (§1.1), so every gesture on its wires
    // lowers to something the stack already had: re-route = reorder, and
    // **disconnect = bypass** - the effect keeps its slot and stops
    // drawing, which is the state its own enable tick sets. The Layer out is
    // the one box with no effect to bypass: unplugging it is the layer
    // drawing nothing.

    List<String> chainNames(LayerReference layer) =>
        [for (final e in layer.getEffects()) e.getInfo().name];

    List<bool> chainEnabled(LayerReference layer) =>
        [for (final e in layer.getEffects()) e.enabled()];

    Finder chainInput(LayerReference layer, int i) => find.byKey(ValueKey<String>(
        'graph-socket-effect:${stackIds(layer)[i]}-input'));

    testWidgets('a graph dropped on the image chain preserves stack order through ungroup and undo',
        (tester) async {
      final p = withTwoEffects();
      final project = p.state.project!;
      final graph = p.layer.promoteNodeGroup(
          nodes: [BridgeNodeRef.effect(p.layer.getEffects().first.id())],
          name: 'Soft');
      const size = Size(1400, 700);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(state: p.state, uiState: p.uiState,
          size: size, child: Column(children: [
            Draggable<CompDragData>(
              data: NodeGraphDragData(graph, 'Soft'),
              dragAnchorStrategy: pointerDragAnchorStrategy,
              hitTestBehavior: HitTestBehavior.opaque,
              feedback: const SizedBox(width: 8, height: 8),
              child: const SizedBox(key: ValueKey('graph-drag-source'), width: 60, height: 20),
            ),
            const Expanded(child: GraphPanelFrb()),
          ])));
      await tester.pumpAndSettle();
      final start = tester.getCenter(find.byKey(const ValueKey('graph-drag-source')));
      final middle = (tester.getCenter(socket(effectKey(p.layer), 'output')) +
          tester.getCenter(chainInput(p.layer, 1))) / 2;
      await tester.dragFrom(start, middle - start);
      await tester.pumpAndSettle();
      expect(chainNames(p.layer), ['blur', 'node_graph', 'exposure']);
      final placed = p.layer.getEffects()[1].id();
      final comp = p.uiState.selectedComp!;
      comp.expandGraphInstance(layer: p.layer, effect: placed,
          grouped: false, x: 220, y: 120);
      expect(chainNames(p.layer), ['blur', 'blur', 'exposure']);
      expect(p.layer.getGraph().wiring.groups, isEmpty);
      project.undo();
      expect(p.layer.getEffects()[1].id(), placed);
      project.undo();
      expect(chainNames(p.layer), ['blur', 'exposure']);
    });

    testWidgets('a chain wire dropped on empty bypasses the fed effect',
        (tester) async {
      final p = withTwoEffects();
      await mount(tester, p);
      expect(chainNames(p.layer), ['blur', 'exposure']);

      final at = tester.getCenter(chainInput(p.layer, 1));
      await tester.dragFrom(at, const Offset(40, 220));
      await tester.pump();

      expect(chainNames(p.layer), ['blur', 'exposure'],
          reason: 'the effect keeps its slot in the stack');
      expect(chainEnabled(p.layer), [true, false],
          reason: 'and stops drawing - the state its own tick sets');
      expect(find.byKey(const ValueKey<String>('fx-console-bar')), findsNothing,
          reason: 'a wire being taken off is not a wire looking for a node');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(chainEnabled(p.layer), [true, true],
          reason: 'one gesture, one undo step');
    });

    testWidgets('unplugging the Layer out leaves the layer drawing nothing',
        (tester) async {
      final p = withTwoEffects();
      await mount(tester, p);

      final at = tester
          .getCenter(find.byKey(const ValueKey<String>('graph-socket-out-image')));
      await tester.dragFrom(at, const Offset(40, 220));
      await tester.pump();

      expect(p.layer.getGraph().wiring.outUnwired, isTrue,
          reason: 'the layer itself is what came unplugged');
      expect(chainNames(p.layer), ['blur', 'exposure'],
          reason: 'and it cost the stack nothing');
      expect(chainEnabled(p.layer), [true, true],
          reason: 'no effect was bypassed by it either');

      final from = tester.getCenter(find.byKey(
          ValueKey<String>('graph-socket-effect:${stackIds(p.layer)[1]}-output')));
      await tester.dragFrom(from, at - from);
      await tester.pump();
      expect(p.layer.getGraph().wiring.outUnwired, isFalse);
    });

    testWidgets('a chain wire dropped on another chain input reorders',
        (tester) async {
      final p = withTwoEffects();
      await mount(tester, p);

      final from = tester.getCenter(chainInput(p.layer, 0));
      final to = tester.getCenter(chainInput(p.layer, 1));
      await tester.dragFrom(from, to - from);
      await tester.pump();

      expect(chainNames(p.layer), ['exposure', 'blur'],
          reason: 'rewiring the chain is a reorder (§1.1)');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(chainNames(p.layer), ['blur', 'exposure'],
          reason: 'one reorder op, one undo step');
    });

    Directory library() {
      final dir = Directory.systemTemp.createTempSync('lumit-groups');
      addTearDown(() {
        try {
          dir.deleteSync(recursive: true);
        } catch (_) {}
      });
      return dir;
    }

    Finder driverBox(UuidValue id) =>
        find.byKey(ValueKey<String>('graph-node-driver:$id'));

    /// **Naming a set is one act with two halves**: the frame appears on
    /// the canvas and the same name goes into the library, so a rig that took
    /// five minutes to wire is one row in the search from then on. An effect
    /// is saved with the drivers beside it.
    testWidgets('Save group names the pick, frames it and writes a file',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(60, 300));
      final smooth = seedDriver(p.layer, 'smooth', const Offset(320, 300));
      final dir = library().path;
      await mount(tester, p, groupLibrary: () => dir);

      await clickBox(tester, driverBox(wiggle));
      await clickBox(tester, driverBox(smooth),
          held: LogicalKeyboardKey.controlLeft);
      await clickBox(
          tester,
          find.byKey(ValueKey<String>('graph-node-${effectKey(p.layer)}')),
          held: LogicalKeyboardKey.controlLeft);
      await tester.tapAt(
          tester.getCenter(
              find.byKey(ValueKey<String>('graph-node-${effectKey(p.layer)}'))),
          buttons: kSecondaryMouseButton,
          kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('graph-menu-save-group')));
      await tester.pumpAndSettle();
      await tester.enterText(
          find.byKey(const ValueKey('graph-group-name')), 'Audio rig');
      await tester.tap(find.byKey(const ValueKey('graph-group-ok')));
      await tester.pumpAndSettle();

      final group = p.layer.getGraph().wiring.groups.single;
      expect(group.name, 'Audio rig', reason: 'the group takes the name');
      expect(group.members, hasLength(3));
      expect(group.colour, isNot(0),
          reason: 'index 0 is the quiet default of the palette, not a region');
      final saved = File('$dir/Audio rig.lumgrp');
      expect(saved.existsSync(), isTrue);
      expect(saved.readAsStringSync(), contains('"effects"'),
          reason: 'the blur is in the file with the drivers');
      expect(find.byKey(const ValueKey<String>('graph-group-0')),
          findsOneWidget,
          reason: 'and the frame is drawn behind its members');
    });

    /// **The wires inside come back wired** — the whole reason a group is worth
    /// saving — and the drop is one undo step.
    testWidgets('a saved group is offered by the search and dropped whole',
        (tester) async {
      final p = withBlur();
      final wiggle = seedDriver(p.layer, 'wiggle', const Offset(60, 300));
      final smooth = seedDriver(p.layer, 'smooth', const Offset(320, 300));
      final graph = p.layer.getGraph();
      p.layer.setGraph(
        drivers: p.layer.getGraphDrivers(),
        wiring: BridgeGraphWiring(
          edges: [
            ...graph.wiring.edges,
            BridgeGraphEdge(
              from: BridgeOutputRef.driver(node: wiggle, port: 'value'),
              to: BridgeInputRef.param(
                  node: BridgeNodeRef.driver(smooth), port: 'value'),
            ),
          ],
          layout: graph.wiring.layout,
          exposed: graph.wiring.exposed,
          groups: graph.wiring.groups,
          outUnwired: false,
        ),
      );
      final path = '${library().path}/Audio rig.lumgrp';
      File(path).writeAsStringSync(p.layer.saveNodeGroup(
        name: 'Audio rig',
        colour: 2,
        nodes: [BridgeNodeRef.driver(wiggle), BridgeNodeRef.driver(smooth)],
      ));
      p.uiState.model.refresh();

      await mount(tester, p,
          groups: () =>
              [
                BridgePresetInfo(
                    name: 'Audio rig', path: path, group: '', keyed: false)
              ]);
      await tester.tapAt(const Offset(600, 500));
      await tester.pump();
      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.consoleClaim!(), isTrue);
      await tester.pump();
      // The saved groups list after every driver and effect, past the list's
      // fold — so reach the row the way a hand does, by typing.
      await tester.enterText(
          find.byKey(const ValueKey('fx-console-query')), 'audio rig');
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-Audio rig')));
      await tester.pump();

      expect(p.layer.getGraphDrivers(), hasLength(4),
          reason: 'the two saved boxes arrived beside the two they came from');
      final dropped = p.layer.getGraph().wiring.groups.single;
      expect(dropped.name, 'Audio rig');
      expect(dropped.colour, 2);
      expect(p.layer.getGraph().wiring.edges, hasLength(2),
          reason: 'the wire inside the set came back, re-pointed');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getGraphDrivers(), hasLength(2),
          reason: 'one undo takes the whole rig away');
      expect(p.layer.getGraph().wiring.groups, isEmpty);
    });

    testWidgets('an effect or a driver dragged onto the canvas is added',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      layer.addEffect(name: 'blur');
      p.uiState.selectedLayer.value = layer;
      p.uiState.model.refresh();
      const size = Size(900, 600);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      Widget source(String name, String key) => Draggable<EffectDragData>(
            data: EffectDragData(name, name),
            hitTestBehavior: HitTestBehavior.opaque,
            feedback: const SizedBox(width: 8, height: 8),
            child: SizedBox(key: ValueKey<String>(key), width: 60, height: 20),
          );
      await tester.pumpWidget(hostPanel(
        child: Column(children: [
          Row(children: [
            source('exposure', 'drag-effect'),
            source('wiggle', 'drag-driver'),
          ]),
          const Expanded(child: GraphPanelFrb()),
        ]),
        state: p.state,
        uiState: p.uiState,
        size: size,
      ));
      await tester.pump();
      final was = comp.documentRevision();

      await tester.drag(find.byKey(const ValueKey<String>('drag-effect')),
          const Offset(300, 350),
          warnIfMissed: false);
      await tester.pumpAndSettle();
      expect([for (final e in layer.getEffects()) e.getInfo().name],
          ['blur', 'exposure']);
      expect(comp.documentRevision(), was + 1, reason: 'one op');

      await tester.drag(find.byKey(const ValueKey<String>('drag-driver')),
          const Offset(300, 350),
          warnIfMissed: false);
      await tester.pumpAndSettle();
      final drivers = layer.getGraphDrivers();
      expect(drivers, hasLength(1));
      final from =
          tester.getTopLeft(find.byKey(const ValueKey<String>('drag-driver')));
      final box = tester.getTopLeft(find.byKey(
          ValueKey<String>('graph-node-driver:${drivers.single.id()}')));
      expect((box - (from + const Offset(300, 350))).distance, lessThan(1),
          reason: 'the driver sits where it was let go');
      expect(comp.documentRevision(), was + 2, reason: 'one op');
    });
  });
}
