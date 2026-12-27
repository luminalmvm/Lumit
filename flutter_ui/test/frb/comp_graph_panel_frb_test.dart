// What the node graph composition's canvas *does*: the gestures, and what
// each one commits (docs/impl/node-graph-comp.md §4.2).
//
// Every document operation here is genuine (see frb_test_support.dart), so a
// claim about "one undo step" is a claim about the real journal. The two rules
// these tests exist to hold are the layer canvas's own:
//
//  * **one gesture, one undo step**. A wire, a delete, a twirl and a tick each
//    come back whole with a single undo; and
//  * **the panel declines what it can decline itself**. A number dropped on an
//    image socket never reaches the engine, because both types are in the read
//    model already.

import 'dart:typed_data' show Float64List;

import 'package:flutter/gestures.dart'
    show PointerDeviceKind, kDoubleTapMinTime, kSecondaryMouseButton;
import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/comp_graph_panel.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart'
    show cachedListParameters, defaultEffectValue;
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/node_panel.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/shell/fx_console_frb.dart'
    show lastKnownPointerPosition;
import 'package:lumit_flutter/shell/menu_bar_frb.dart'
    show copySelectionFrb, pasteSelectionFrb;
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/comp_graph.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart' show BridgeNodeRef;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart' show BridgePortType;
import 'package:lumit_flutter/src/rust/api/wire_tie.dart';
import 'package:lumit_flutter/src/rust/lib.dart' show F64Array4;
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

const String _cat = 'fx-console-cat-';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  test('an open box lists a group the schema folds shut, and a curve', () {
    const fx = 'clone_to_points';
    final params = cachedListParameters(fx);
    final values = {
      for (final p in params)
        if (defaultEffectValue(p.kind) case final v?) p.id: v,
    };
    final box = compBoxRows(fx, params, values, {});
    final open = [for (final p in box.open) p.id];
    expect(
        open, containsAll(['time_offset', 'time_step', 'time_samples']));
    expect(box.kickers['time_offset'], 'Time');
    // A shut box still shows nothing at the defaults.
    expect(box.telling, isEmpty);

    // The panel's order: loose rows, the groups it folds shut, then Mix and
    // Matte under the Compositing heading.
    final glow = cachedListParameters('glow');
    final lit = compBoxRows('glow', glow, {
      for (final p in glow)
        if (defaultEffectValue(p.kind) case final v?) p.id: v,
    }, {});
    expect(
        [for (final p in lit.open) p.id],
        containsAllInOrder(
            ['rolloff', 'chromatic_angle', 'mix', 'blend', 'matte']));
    expect(lit.kickers['mix'], 'Compositing');

    // A curve is a row like any other.
    final curves = cachedListParameters('curves');
    final shown = compBoxRows('curves', curves, {
      for (final p in curves)
        if (defaultEffectValue(p.kind) case final v?) p.id: v,
    }, {});
    expect([for (final p in shown.open) p.id],
        containsAll(['master', 'red', 'green', 'blue', 'alpha']));
  });

  group('Node graph canvas (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference graph})
        withGraph() {
      final p = freshProject();
      final graph = p.state.project!.newNodeGraph(name: 'Graph');
      p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(graph);
      p.uiState.model.refresh();
      return (state: p.state, uiState: p.uiState, graph: graph);
    }

    Future<void> mount(WidgetTester tester, dynamic p,
        {Widget? child, Size size = const Size(900, 600)}) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: child ?? const GraphPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: size,
      ));
      await tester.pump();
    }

    BridgeCompWiring wiringWith(
      BridgeCompWiring w, {
      List<BridgeReadNode>? reads,
      List<BridgeInputNode>? inputs,
      List<BridgeCompEdge>? edges,
      List<BridgeCompNodePosition>? layout,
    }) =>
        BridgeCompWiring(
          reads: reads ?? w.reads,
          inputs: inputs ?? w.inputs,
          output: w.output,
          edges: edges ?? w.edges,
          layout: layout ?? w.layout,
          exposed: w.exposed,
          groups: w.groups,
        );

    UuidValue fresh() => UuidValue.fromString(const Uuid().v4());

    UuidValue seedReadOf(
        CompositionReference graph, UuidValue item, Offset at) {
      final id = fresh();
      final w = graph.getNodeGraph().wiring;
      graph.setNodeGraph(
        instances: graph.getNodeGraphInstances(),
        wiring: wiringWith(
          w,
          reads: [...w.reads, BridgeReadNode(id: id, item: item)],
          layout: [
            ...w.layout,
            BridgeCompNodePosition(node: id, x: at.dx, y: at.dy),
          ],
        ),
      );
      return id;
    }

    UuidValue seedRead(
            CompositionReference graph, LumitState state, Offset at) =>
        seedReadOf(
            graph,
            state.project!
                .importFootage(path: 'C:/clips/shot.mov')
                .internalid,
            at);

    UuidValue seedFx(CompositionReference graph, String name, Offset at,
        {CompositionReference? bound}) {
      final made = graph.newGraphInstance(name: name, graph: bound);
      final id = made.id();
      final w = graph.getNodeGraph().wiring;
      graph.setNodeGraph(
        instances: [...graph.getNodeGraphInstances(), made],
        wiring: wiringWith(w, layout: [
          ...w.layout,
          BridgeCompNodePosition(node: id, x: at.dx, y: at.dy),
        ]),
      );
      return id;
    }

    UuidValue seedInput(CompositionReference graph, Offset at) {
      final id = fresh();
      final w = graph.getNodeGraph().wiring;
      graph.setNodeGraph(
        instances: graph.getNodeGraphInstances(),
        wiring: wiringWith(
          w,
          inputs: [
            ...w.inputs,
            BridgeInputNode(
              id: id,
              input: BridgeGraphInput(
                id: 'amount',
                label: 'Amount',
                kind: BridgeInputKind.number,
                default_: F64Array4(Float64List(4)),
                min: 0,
                max: 100,
                unit: BridgeUnit.raw,
              ),
            ),
          ],
          layout: [
            ...w.layout,
            BridgeCompNodePosition(node: id, x: at.dx, y: at.dy),
          ],
        ),
      );
      return id;
    }

    Finder socket(UuidValue node, String port) =>
        find.byKey(ValueKey<String>('graph-socket-node:$node-$port'));
    Finder card(UuidValue node) =>
        find.byKey(ValueKey<String>('graph-node-node:$node'));

    Future<void> wire(WidgetTester tester, UuidValue from, String out,
        UuidValue to, String into) async {
      final a = tester.getCenter(socket(from, out));
      final b = tester.getCenter(socket(to, into));
      await tester.dragFrom(a, b - a);
      await tester.pump();
    }

    testWidgets('the console adds a Read, and one undo takes it away',
        (tester) async {
      final p = withGraph();
      await mount(tester, p);
      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.consoleClaim, isNotNull);
      expect(p.uiState.consoleClaim!(), isTrue);
      await tester.pump();

      expect(
          find.byKey(const ValueKey<String>('fx-console-bar')), findsOneWidget);
      // The project's other composition is offered as a Read box; this graph
      // itself is not, since a box reading its own comp is a loop.
      expect(find.byKey(const ValueKey<String>('fx-console-item-Graph')),
          findsNothing);

      final kickers = [
        for (final element in find
            .byWidgetPredicate((w) =>
                w.key is ValueKey<String> &&
                (w.key! as ValueKey<String>).value.startsWith(_cat))
            .evaluate())
          (element.widget.key! as ValueKey<String>)
              .value
              .substring(_cat.length),
      ];
      expect(kickers.take(3).toList(),
          ['*all', l10n.projectTypeComposition, l10n.graphInput]);
      expect(kickers.indexOf(l10n.fxCompositing),
          greaterThan(kickers.indexOf(l10n.fxBlurAndSharpen)),
          reason: 'Merge and Switch come after the effects');
      expect(kickers.indexOf(l10n.fxControls),
          greaterThan(kickers.indexOf(l10n.fxBlurAndSharpen)),
          reason: 'the drivers file under Controls, at the end of the effects');
      await tester.enterText(
          find.byKey(const ValueKey('fx-console-query')), 'Scene');
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-Scene')));
      await tester.pump();

      expect(p.graph.getNodeGraph().wiring.reads, hasLength(1));
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.graph.getNodeGraph().wiring.reads, isEmpty,
          reason: 'one gesture, one undo step');
    });

    /// One picture into two boxes and back through a Merge: the fork a layer
    /// stack cannot draw, and what this canvas exists for.
    testWidgets('an image forks into two boxes and merges', (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(20, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(260, 20));
      final glow = seedFx(p.graph, 'glow', const Offset(260, 240));
      final merge = seedFx(p.graph, 'merge', const Offset(520, 120));
      p.uiState.model.refresh();
      await mount(tester, p);
      final out = p.graph.getNodeGraph().wiring.output;

      await wire(tester, read, 'output', blur, 'input');
      await wire(tester, read, 'output', glow, 'input');
      await wire(tester, blur, 'output', merge, 'input');
      await wire(tester, glow, 'output', merge, 'background');
      await wire(tester, merge, 'output', out, 'input');

      final edges = p.graph.getNodeGraph().wiring.edges;
      expect(edges, hasLength(5),
          reason: 'one output feeds any number of inputs');
      expect(edges.where((e) => e.from == read), hasLength(2),
          reason: 'the fork is two wires out of one socket');
      expect(find.byKey(const ValueKey<String>('comp-graph-canvas')),
          findsOneWidget);
      for (final edge in edges) {
        expect(card(edge.from), findsOneWidget);
        expect(card(edge.to), findsOneWidget);
      }
    });

    testWidgets('a number dropped on an image socket is declined here',
        (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(300, 40));
      final wiggle = seedFx(p.graph, 'wiggle', const Offset(20, 280));
      p.uiState.model.refresh();
      await mount(tester, p);
      final was = p.graph.documentRevision();

      // Out of a value socket into an image one: the direction is right, so
      // the type is the only thing that can refuse it.
      final from = tester.getCenter(socket(wiggle, 'value'));
      final to = tester.getCenter(socket(blur, 'input'));
      await tester.dragFrom(from, to - from);
      await tester.pump();
      expect(p.graph.getNodeGraph().wiring.edges, isEmpty,
          reason: 'a number does not fit a picture, and nothing was committed');
      expect(p.graph.documentRevision(), was,
          reason: 'nothing crossed the bridge');

      await tester.tap(find.byKey(ValueKey<String>('graph-twirl-node:$blur')));
      await tester.pump();
      final twirled = p.graph.documentRevision();
      final radius = tester.getCenter(socket(blur, 'radius'));
      await tester.dragFrom(from, radius - from);
      await tester.pump();

      final edges = p.graph.getNodeGraph().wiring.edges;
      expect(edges, hasLength(1));
      expect(edges.single.toPort, 'radius');
      expect(p.graph.documentRevision(), twirled + 1,
          reason: 'one gesture, one op');
    });

    testWidgets('a composition dragged onto the canvas becomes a Read',
        (tester) async {
      final p = withGraph();
      final scene = p.state.project!.newComposition(name: 'Dropped');
      await mount(
        tester,
        p,
        child: Column(children: [
          Draggable<CompDragData>(
            data: CompDragData(scene, 'Dropped'),
            hitTestBehavior: HitTestBehavior.opaque,
            feedback: const SizedBox(width: 8, height: 8),
            child: const SizedBox(
                key: ValueKey<String>('drag-source'), width: 60, height: 20),
          ),
          const Expanded(child: GraphPanelFrb()),
        ]),
      );

      // The source is a bare box, so the finder is not itself the hit target;
      // the drag lands on the canvas all the same.
      await tester.drag(find.byKey(const ValueKey<String>('drag-source')),
          const Offset(200, 300),
          warnIfMissed: false);
      await tester.pumpAndSettle();

      final reads = p.graph.getNodeGraph().wiring.reads;
      expect(reads, hasLength(1));
      expect(reads.single.item, scene.internalid);
    });

    testWidgets('deleting a wired box heals the gap, in one step',
        (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(20, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(300, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      final out = p.graph.getNodeGraph().wiring.output;

      await wire(tester, read, 'output', blur, 'input');
      await wire(tester, blur, 'output', out, 'input');
      expect(p.graph.getNodeGraph().wiring.edges, hasLength(2));

      p.uiState.activePane.value = Panel.graph.pane();
      await tester.tapAt(tester.getCenter(card(blur)));
      await tester.pump();
      expect(p.uiState.deleteClaim!(), isTrue);
      await tester.pump();

      final edges = p.graph.getNodeGraph().wiring.edges;
      expect(edges, hasLength(1), reason: 'Heal joined the two ends');
      expect(edges.single.from, read);
      expect(edges.single.to, out);

      // Undone as the shell does it: another panel's rebuild reads the model
      // before the change event lands, and the canvas still has to redraw.
      p.state.project!.undo();
      p.uiState.model.layers;
      p.uiState.model.refreshIfMoved();
      await tester.pump();
      expect(p.graph.getNodeGraph().wiring.edges, hasLength(2),
          reason: 'one gesture, one undo step');
      expect(card(blur), findsOneWidget, reason: 'and the box is drawn again');
    });

    testWidgets('exposing a control wires its input and undoes together', (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(380, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      await tester.tap(find.byKey(ValueKey<String>('graph-twirl-node:$blur')));
      await tester.pump();
      await tester.tapAt(tester.getCenter(socket(blur, 'radius')),
          kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text(l10n.nodeExposeInput));
      await tester.pumpAndSettle();
      final wiring = p.graph.getNodeGraph().wiring;
      expect(wiring.edges.single.from, wiring.inputs.single.id);
      expect(wiring.edges.single.to, blur);
      expect(wiring.edges.single.toPort, 'radius');
      p.state.project!.undo();
      expect(p.graph.getNodeGraph().wiring.inputs, isEmpty);
      expect(p.graph.getNodeGraph().wiring.edges, isEmpty);
    });

    testWidgets('the twirl and the tick each commit', (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(60, 40));
      p.uiState.model.refresh();
      await mount(tester, p);

      expect(socket(blur, 'radius'), findsNothing);
      await tester.tap(find.byKey(ValueKey<String>('graph-twirl-node:$blur')));
      await tester.pump();
      expect(socket(blur, 'radius'), findsOneWidget);
      expect(p.graph.getNodeGraph().wiring.exposed, hasLength(1));

      await tester.tap(find.byKey(ValueKey<String>('graph-enable-node:$blur')));
      await tester.pump();
      expect(
        p.graph.getNodeGraph().nodes.firstWhere((n) => n.id == blur).enabled,
        isFalse,
      );

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(
        p.graph.getNodeGraph().nodes.firstWhere((n) => n.id == blur).enabled,
        isTrue,
        reason: 'one gesture, one undo step',
      );
    });

    Offset placeOf(CompositionReference graph, UuidValue id) {
      final p = graph.getNodeGraph().wiring.layout.firstWhere((l) => l.node == id);
      return Offset(p.x, p.y);
    }

    /// How far the canvas moved its boxes to centre them as it opened: where
    /// [box]'s card is drawn against where the document has it.
    Offset panOf(WidgetTester tester, CompositionReference graph, UuidValue box) =>
        tester.getTopLeft(card(box)) -
        tester.getTopLeft(find.byKey(const ValueKey('comp-graph-canvas'))) -
        placeOf(graph, box);

    bool picked(WidgetTester tester, UuidValue id, {int at = 0}) => tester
        .widgetList<GraphNodeCard>(find.byWidgetPredicate(
            (w) => w is GraphNodeCard && w.box.key == compNodeKey(id)))
        .elementAt(at)
        .selected;

    Finder twirl(UuidValue node) =>
        find.byKey(ValueKey<String>('graph-twirl-node:$node'));

    testWidgets('a drag on a box control commits once and moves the box nowhere',
        (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(60, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      await tester.tap(twirl(blur));
      await tester.pump();

      final was = p.graph.documentRevision();
      final field = find.descendant(
          of: card(blur),
          matching: find.byKey(ValueKey<String>('fx-float-$blur-radius')));
      final drag = await tester.startGesture(tester.getCenter(field));
      for (var i = 0; i < 8; i++) {
        await drag.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      await drag.up();
      await tester.pump();

      expect(p.graph.documentRevision(), was + 1,
          reason: 'one drag, one op');
      final radius = p.graph
          .getNodeGraphInstances()
          .firstWhere((i) => i.id() == blur)
          .getInfo()
          .values
          .where((v) => v.id == 'radius')
          .map((v) => v.value)
          .single;
      expect(stillValue((radius as BridgeEffectValue_Float).field0),
          isNot(closeTo(30, 0.001)));
      expect(placeOf(p.graph, blur), const Offset(60, 40),
          reason: 'the value moved, the box did not');
    });

    /// The picked box is edited in the Node panel too. Backspace typed into its well is the well's, not the canvas's
    /// Delete, which would take the box with it.
    testWidgets("a Node panel row edits its box in one op, undone in one",
        (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(60, 40));
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        child: const Row(children: [
          SizedBox(width: 600, child: GraphPanelFrb()),
          Expanded(child: NodePanelFrb()),
        ]),
      );
      await tester.tapAt(tester.getCenter(card(blur)));
      await tester.pump();

      double radius() {
        final values = p.graph
            .getNodeGraphInstances()
            .firstWhere((i) => i.id() == blur)
            .getInfo()
            .values;
        final value =
            values.where((v) => v.id == 'radius').map((v) => v.value).single;
        return stillValue((value as BridgeEffectValue_Float).field0);
      }

      final was = p.graph.documentRevision();
      final field = find.byKey(ValueKey<String>('fx-float-$blur-radius'));
      final typing =
          find.descendant(of: field, matching: find.byType(EditableText));
      await tester.tap(field);
      await tester.pump();
      await tester.enterText(typing, '12');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(radius(), closeTo(12, 0.001));
      expect(p.graph.documentRevision(), was + 1, reason: 'one op');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(radius(), closeTo(30, 0.001), reason: 'one undo step');

      await tester.tap(field);
      await tester.pump();
      expect(typing, findsOneWidget, reason: 'the key goes to the well');
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pump();
      expect(card(blur), findsOneWidget);
    });

    // --- A box lists what the Effect controls panel lists. The rows are
    // derived by that panel's own rules, so a box and the panel can never
    // disagree about what an effect is showing.

    testWidgets("a Node graph box's Open graph row goes in", (tester) async {
      final p = withGraph();
      final inner = p.state.project!.newNodeGraph(name: 'Inner');
      final nested =
          seedFx(p.graph, 'node_graph', const Offset(60, 40), bound: inner);
      p.uiState.model.refresh();
      await mount(tester, p);

      await tester.tapAt(tester.getCenter(card(nested)),
          buttons: kSecondaryMouseButton, kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey<String>('graph-menu-enter')));
      await tester.pumpAndSettle();
      expect(p.uiState.selectedComp?.internalid, inner.internalid,
          reason: 'the row opens the graph the box applies');
    });

    Future<void> editShader(
        WidgetTester tester, Finder edit, String source) async {
      await tester.tap(edit);
      await tester.pumpAndSettle();
      await tester.enterText(
          find.byKey(const ValueKey<String>('shader-editor-code')), source);
      await tester.pump(const Duration(milliseconds: 500));
      await tester
          .tap(find.byKey(const ValueKey<String>('shader-editor-apply')));
      await tester.pumpAndSettle();
    }

    String? shaderOn(CompositionReference graph, UuidValue node) => graph
        .getNodeGraphInstances()
        .firstWhere((i) => i.id() == node)
        .shaderSource();

    const shader = 'fn shade(uv: vec2<f32>) -> vec4<f32> {\n'
        '    return lumit_sample(uv);\n'
        '}\n';

    testWidgets("a Custom shader box's Edit shader applies to the graph",
        (tester) async {
      final p = withGraph();
      final box = seedFx(p.graph, 'custom_shader', const Offset(60, 40));
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        child: const Row(children: [
          SizedBox(width: 600, child: GraphPanelFrb()),
          Expanded(child: NodePanelFrb()),
        ]),
      );
      await tester.tapAt(tester.getCenter(card(box)));
      await tester.pump();

      final was = p.graph.documentRevision();
      await editShader(tester,
          find.byKey(ValueKey<String>('fx-action-$box-edit')), shader);
      expect(shaderOn(p.graph, box), shader);
      expect(p.graph.documentRevision(), was + 1, reason: 'one op');
    });

    testWidgets("a double-click opens a Custom shader box's inner graph",
        (tester) async {
      final p = withGraph();
      final box = seedFx(p.graph, 'custom_shader', const Offset(60, 40));
      p.uiState.model.refresh();
      await mount(tester, p);

      expect(find.byKey(ValueKey<String>('shader-thumb-empty-$box')),
          findsOneWidget,
          reason: 'the box carries the picture of its inner graph');
      final at = tester.getTopLeft(card(box)) + const Offset(75, 30);
      await tester.tapAt(at);
      await tester.pump(kDoubleTapMinTime);
      await tester.tapAt(at);
      await tester.pump();
      expect(find.byKey(const ValueKey<String>('shader-breadcrumb')),
          findsOneWidget);
      expect(find.byKey(const ValueKey<String>('shader-crumb-layer')),
          findsNothing,
          reason: 'a node graph has no layer to name');

      String? inner() => p.graph
          .getNodeGraphInstances()
          .firstWhere((i) => i.id() == box)
          .shaderGraph();
      final was = p.graph.documentRevision();
      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.consoleClaim!(), isTrue);
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-UV')));
      await tester.pump();
      expect(inner(), contains('"uv"'));
      expect(p.graph.documentRevision(), was + 1, reason: 'one op');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(inner(), isNull, reason: 'one undo step');

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(card(box), findsOneWidget,
          reason: 'Escape returns to the node graph');
    });

    testWidgets('the marquee and a wire land on an open box', (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(20, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(300, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      await tester.tap(twirl(blur));
      await tester.pump();

      await wire(tester, read, 'output', blur, 'input');
      expect(p.graph.getNodeGraph().wiring.edges, hasLength(1));

      final canvas =
          tester.getTopLeft(find.byKey(const ValueKey('comp-graph-canvas')));
      await tester.dragFrom(
          canvas + const Offset(280, 20), const Offset(440, 300));
      await tester.pump();
      expect(picked(tester, blur), isTrue);
      expect(picked(tester, read), isFalse);
    });

    testWidgets('a picked box publishes itself and the Node panel follows it',
        (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(60, 40));
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        child: const Row(children: [
          SizedBox(width: 600, child: GraphPanelFrb()),
          Expanded(child: NodePanelFrb()),
        ]),
      );

      await tester.tapAt(tester.getCenter(card(blur)));
      await tester.pump();
      expect(p.uiState.compGraphNode.value?.id, blur);
      expect(p.uiState.compGraphNode.value?.picture, isTrue,
          reason: 'a box that makes a picture offers the Viewer chip');
      expect(find.byKey(ValueKey<String>('node-row-$blur-radius')),
          findsOneWidget);

      final field = find.byKey(ValueKey<String>('fx-float-$blur-radius'));
      await tester.tap(field);
      await tester.pump();
      await tester.enterText(find.descendant(of: field, matching: find.byType(EditableText)), '12');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();

      final values = p.graph
          .getNodeGraphInstances()
          .firstWhere((i) => i.id() == blur)
          .getInfo()
          .values;
      expect(
        values.where((v) => v.id == 'radius').map((v) => v.value).single,
        isA<BridgeEffectValue_Float>().having(
            (v) => stillValue(v.field0), 'radius', closeTo(12, 0.001)),
      );
    });

    testWidgets('a box added while one is picked is wired after it',
        (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(20, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      final out = p.graph.getNodeGraph().wiring.output;
      await wire(tester, read, 'output', out, 'input');

      p.uiState.activePane.value = Panel.graph.pane();
      await tester.tapAt(tester.getCenter(card(read)));
      await tester.pump();
      expect(p.uiState.consoleClaim!(), isTrue);
      await tester.pump();
      await tester.enterText(
          find.byKey(const ValueKey('fx-console-query')), 'exposure');
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-Exposure')));
      await tester.pump();

      final edges = p.graph.getNodeGraph().wiring.edges;
      final added = p.uiState.compGraphNode.value!.id;
      expect(edges, hasLength(2));
      expect(
        edges.where((e) => e.from == read && e.to == added),
        hasLength(1),
        reason: 'the new box sits after the one that was picked',
      );
      expect(
        edges.where((e) => e.from == added && e.to == out),
        hasLength(1),
        reason: 'and it took over feeding the Output',
      );
    });

    testWidgets('dropping a Project graph on a wire and expanding keeps both ends',
        (tester) async {
      final p = withGraph();
      final project = p.state.project!;
      final scene = project.newComposition(name: 'Stack');
      final layer = scene.addSequenceLayer();
      layer.addEffect(name: 'blur');
      final inner = layer.promoteNodeGroup(
          nodes: [BridgeNodeRef.effect(layer.getEffects().single.id())],
          name: 'Soft');
      final control = seedInput(inner, const Offset(10, 350));
      final ports = inner.getNodeGraph().wiring;
      inner.setNodeGraph(instances: inner.getNodeGraphInstances(),
          wiring: wiringWith(ports, edges: [
            ...ports.edges,
            BridgeCompEdge(from: control, fromPort: 'value',
                to: inner.getNodeGraphInstances().single.id(), toPort: 'radius'),
          ]));
      final read = seedRead(p.graph, p.state, const Offset(40, 40));
      p.uiState.model.refresh();
      await mount(tester, p, child: Column(children: [
        Draggable<CompDragData>(
          data: NodeGraphDragData(inner, 'Soft'),
          dragAnchorStrategy: pointerDragAnchorStrategy,
          hitTestBehavior: HitTestBehavior.opaque,
          feedback: const SizedBox(width: 8, height: 8),
          child: const SizedBox(key: ValueKey('source'), width: 60, height: 20),
        ),
        const Expanded(child: GraphPanelFrb()),
      ]));
      final out = p.graph.getNodeGraph().wiring.output;
      await wire(tester, read, 'output', out, 'input');
      final middle = (tester.getCenter(socket(read, 'output')) +
          tester.getCenter(socket(out, 'input'))) / 2;
      final start = tester.getCenter(find.byKey(const ValueKey('source')));
      await tester.dragFrom(start, middle - start);
      await tester.pumpAndSettle();
      final box = p.graph.getNodeGraphInstances().single;
      final id = box.id();
      expect(box.getInfo().nodeGraphComp, inner.internalid);
      void connected(UuidValue node) {
        final w = p.graph.getNodeGraph().wiring;
        expect(w.edges, hasLength(2));
        expect(w.edges.any((e) => e.from == read && e.to == node), isTrue);
        expect(w.edges.any((e) => e.from == node && e.to == out), isTrue);
      }
      connected(id);
      final recursive = inner.newGraphInstance(name: 'node_graph', graph: p.graph);
      expect(() => inner.setNodeGraph(
          instances: [...inner.getNodeGraphInstances(), recursive],
          wiring: inner.getNodeGraph().wiring), throwsA(isA<BridgeError>()));
      expect(inner.getNodeGraphInstances().single.getInfo().name, 'blur');
      connected(id);
      final animated = BridgeEffectValue.float(BridgeScalar.keyframed([
        for (final frame in [2, 15])
          BridgeKeyframe(time: p.graph.timeOfFrame(frame: frame), value: frame.toDouble(),
              interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear()),
      ]));
      box.setValue(id: 'amount', value: animated);
      p.graph.setNodeGraph(instances: [box], wiring: p.graph.getNodeGraph().wiring);
      final copy = p.graph.makeGraphIndependent(effect: id);
      final detached = p.graph.getNodeGraphInstances().single;
      expect(detached.getInfo().nodeGraphComp, copy.internalid);
      expect(detached.getValue(id: 'amount'), animated);
      connected(id);
      project.undo();
      expect(p.graph.getNodeGraphInstances().single.getInfo().nodeGraphComp, inner.internalid);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      await tester.tapAt(tester.getCenter(card(id)), kind: PointerDeviceKind.mouse,
          buttons: kSecondaryMouseButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text(l10n.graphExpandInline));
      await tester.pumpAndSettle();
      final local = p.graph.getNodeGraphInstances().single;
      expect(local.getInfo().name, 'blur');
      expect(local.getValue(id: 'radius'), animated);
      expect(local.id(), isNot(inner.getNodeGraphInstances().single.id()));
      connected(local.id());
      expect(p.graph.getNodeGraph().wiring.groups.single.members, [local.id()]);
      final saved = p.graph.saveGraphSelection(nodes: [local.id()], name: 'Saved');
      expect(saved.getNodeGraph().wiring.inputs.single.input.kind, BridgeInputKind.picture);
      expect(saved.getNodeGraph().wiring.edges, hasLength(2));
      project.undo();
      project.undo();
      connected(id);
      expect(p.graph.getNodeGraphInstances().single.getValue(id: 'amount'), animated);
      project.undo();
      project.undo();
      expect(p.graph.getNodeGraph().wiring.edges.single.from, read);
    });

    testWidgets('a box dropped on a wire is spliced in', (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(40, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(40, 300));
      p.uiState.model.refresh();
      await mount(tester, p);
      final out = p.graph.getNodeGraph().wiring.output;
      await wire(tester, read, 'output', out, 'input');
      expect(p.graph.getNodeGraph().wiring.edges, hasLength(1));

      final from = tester.getCenter(socket(read, 'output'));
      final to = tester.getCenter(socket(out, 'input'));
      final middle = (from + to) / 2;
      final box = tester.getCenter(card(blur));
      await tester.dragFrom(box, middle - box);
      await tester.pump();

      final edges = p.graph.getNodeGraph().wiring.edges;
      expect(edges, hasLength(2), reason: 'the wire split in two');
      expect(edges.where((e) => e.from == read && e.to == blur), hasLength(1));
      expect(edges.where((e) => e.from == blur && e.to == out), hasLength(1));
    });

    testWidgets('a right-button drag ties wires, and a moved box keeps the tie',
        (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(40, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(500, 40));
      final glow = seedFx(p.graph, 'glow', const Offset(500, 300));
      p.uiState.model.refresh();
      await mount(tester, p);
      await wire(tester, read, 'output', blur, 'input');
      await wire(tester, read, 'output', glow, 'input');

      final x = (tester.getCenter(socket(read, 'output')).dx +
              tester.getCenter(socket(blur, 'input')).dx) /
          2;
      final mouse = await tester.createGesture(
          kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
      await mouse.down(Offset(x, 30));
      await mouse.moveTo(Offset(x, 580));
      await mouse.up();
      await mouse.removePointer();
      await tester.pumpAndSettle();
      expect(p.graph.getNodeGraphTies().single.wires, hasLength(2));

      await tester.drag(card(glow), const Offset(0, 60));
      await tester.pumpAndSettle();
      expect(p.graph.getNodeGraphTies(), hasLength(1));
    });

    testWidgets('a picked tie is let go when the Node panel picks a box',
        (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(40, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(500, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      await wire(tester, read, 'output', blur, 'input');
      final a = tester.getCenter(socket(read, 'output'));
      final b = tester.getCenter(socket(blur, 'input'));
      final key = p.graph.getNodeGraph().wiring.edges.single;
      p.graph.setNodeGraphTies(ties: [
        BridgeWireTie(
            x: 300, y: 60, wires: ['node:${key.to}/${key.toPort}'], point: true),
      ]);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(p.graph.getNodeGraphTies(), hasLength(1));
      final state = tester.state(find.byType(CompGraphPanel)) as dynamic;
      final tie = p.graph.getNodeGraphTies().single;
      final origin = tester.getCenter(socket(read, 'output'));
      expect(a, origin);
      expect(b, isNot(origin));
      final box = tester.getTopLeft(card(blur));
      await tester.tapAt(box + Offset(tie.x - 500, tie.y - 40));
      await tester.pump();
      expect(state.tieView().lit, 0);

      p.uiState.activePane.value = Panel.graph.pane();
      p.uiState.compGraphPickAsk.value = (id: blur);
      await tester.pump();
      expect(p.uiState.deleteClaim!(), isTrue);
      await tester.pump();
      expect(card(blur), findsNothing);
      expect(card(read), findsOneWidget);
    });

    testWidgets('Escape puts a pulled wire and a dragged box back',
        (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(40, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(500, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      await wire(tester, read, 'output', blur, 'input');
      final was = tester.getTopLeft(card(blur));
      for (final from in [
        tester.getCenter(socket(blur, 'input')),
        was + const Offset(40, 8),
      ]) {
        final press = await tester.startGesture(from);
        await press.moveBy(const Offset(-80, 200));
        await tester.pump();
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await press.moveBy(const Offset(-10, 20));
        await tester.pump();
        await press.up();
        await tester.pumpAndSettle();
        expect(p.graph.getNodeGraph().wiring.edges, hasLength(1));
        expect(tester.getTopLeft(card(blur)), was);
      }
    });

    testWidgets('a new Input never takes a deleted one\'s id', (tester) async {
      final p = withGraph();
      await mount(tester, p);
      p.uiState.activePane.value = Panel.graph.pane();
      Future<String> add() async {
        p.uiState.consoleClaim!();
        await tester.pump();
        final word = compInputKindWord(BridgeInputKind.number);
        await tester.enterText(
            find.byKey(const ValueKey('fx-console-query')), word);
        await tester.pump();
        await tester
            .tap(find.byKey(ValueKey<String>('fx-console-item-$word')).first);
        await tester.pump();
        return p.graph.getNodeGraph().wiring.inputs.single.input.id;
      }

      final first = await add();
      expect(p.uiState.deleteClaim!(), isTrue);
      await tester.pump();
      expect(p.graph.getNodeGraph().wiring.inputs, isEmpty);
      expect(await add(), isNot(first));
    });

    testWidgets('a wired Input takes a new Kind and drops the wire',
        (tester) async {
      final p = withGraph();
      final input = seedInput(p.graph, const Offset(60, 40));
      final blur = seedFx(p.graph, 'blur', const Offset(300, 40));
      final w = p.graph.getNodeGraph().wiring;
      final port = p.graph
          .getNodeGraph()
          .nodes
          .firstWhere((n) => n.id == blur)
          .inputs
          .firstWhere((s) => s.portType == BridgePortType.number)
          .id;
      p.graph.setNodeGraph(
        instances: p.graph.getNodeGraphInstances(),
        wiring: BridgeCompWiring(
          reads: w.reads,
          inputs: w.inputs,
          output: w.output,
          edges: [
            BridgeCompEdge(
                from: input, fromPort: 'value', to: blur, toPort: port),
          ],
          layout: w.layout,
          exposed: w.exposed,
          groups: w.groups,
        ),
      );
      p.uiState.model.refresh();
      await mount(tester, p,
          child: const Row(children: [
            SizedBox(width: 600, child: GraphPanelFrb()),
            Expanded(child: NodePanelFrb()),
          ]));
      await tester.tapAt(tester.getCenter(card(input)));
      await tester.pump();
      tester
          .widget<BareDropdown<BridgeInputKind>>(
              find.byKey(const ValueKey('node-input-kind')))
          .onChanged!(BridgeInputKind.colour);
      await tester.pump();
      final now = p.graph.getNodeGraph().wiring;
      expect(now.inputs.single.input.kind, BridgeInputKind.colour);
      expect(now.inputs.single.input.default_.toList(), [1, 1, 1, 1]);
      expect(now.edges, isEmpty);
      p.state.project!.undo();
      expect(p.graph.getNodeGraph().wiring.edges, hasLength(1));
    });

    testWidgets('an Input box draws its five facts, and the label commits',
        (tester) async {
      final p = withGraph();
      final input = seedInput(p.graph, const Offset(60, 40));
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        child: const Row(children: [
          SizedBox(width: 600, child: GraphPanelFrb()),
          Expanded(child: NodePanelFrb()),
        ]),
      );

      await tester.tapAt(tester.getCenter(card(input)));
      await tester.pump();
      expect(p.uiState.compGraphNode.value?.id, input);
      expect(p.uiState.compGraphNode.value?.picture, isFalse,
          reason: 'a value Input makes no picture, so it offers no chip');
      expect(find.byKey(const ValueKey('node-input-kind')), findsOneWidget);
      expect(find.byKey(const ValueKey('node-input-min')), findsOneWidget);
      expect(find.byKey(const ValueKey('node-input-max')), findsOneWidget);
      expect(find.byKey(const ValueKey('node-input-unit')), findsOneWidget);

      await tester.enterText(
          find.byKey(const ValueKey('node-input-label')), 'Wobble');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(
        p.graph.getNodeGraph().wiring.inputs.single.input.label,
        'Wobble',
      );

      // An undo puts the label back, and the field with it: stale text here
      // was written back by the next lost-focus submit.
      FocusManager.instance.primaryFocus?.unfocus();
      await tester.pump();
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(
        tester
            .widget<HouseTextField>(
                find.byKey(const ValueKey('node-input-label')))
            .controller
            .text,
        'Amount',
      );
    });

    testWidgets('a name being typed goes to its own Input when another is picked',
        (tester) async {
      final p = withGraph();
      final first = seedInput(p.graph, const Offset(60, 40));
      final second = seedInput(p.graph, const Offset(60, 300));
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        child: const Row(children: [
          SizedBox(width: 600, child: GraphPanelFrb()),
          Expanded(child: NodePanelFrb()),
        ]),
      );
      String label(UuidValue id) => p.graph
          .getNodeGraph()
          .wiring
          .inputs
          .firstWhere((i) => i.id == id)
          .input
          .label;

      await tester.tapAt(tester.getCenter(card(first)));
      await tester.pump();
      await tester.enterText(
          find.byKey(const ValueKey('node-input-label')), 'Wobble');
      await tester.tapAt(tester.getCenter(card(second)));
      await tester.pump();
      await tester.pump();
      expect(p.uiState.compGraphNode.value?.id, second);
      expect(label(first), 'Wobble');
      expect(label(second), 'Amount');
    });

    /// A nested graph's Inputs are rows on the box that applies it (§1.5), so
    /// the panel draws the derived half of the list as well as the declared.
    testWidgets('a nested Node graph box draws the graph\'s Input row',
        (tester) async {
      final p = withGraph();
      final inner = p.state.project!.newNodeGraph(name: 'Inner');
      seedInput(inner, const Offset(20, 20));
      final nested =
          seedFx(p.graph, 'node_graph', const Offset(60, 40), bound: inner);
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        child: const Row(children: [
          SizedBox(width: 600, child: GraphPanelFrb()),
          Expanded(child: NodePanelFrb()),
        ]),
      );

      await tester.tapAt(tester.getCenter(card(nested)));
      await tester.pump();
      expect(find.byKey(ValueKey<String>('node-row-$nested-amount')),
          findsOneWidget,
          reason: "the graph's own Input is a row on the box");
    });

    Future<void> pickExposure(WidgetTester tester) async {
      expect(
          find.byKey(const ValueKey<String>('fx-console-bar')), findsOneWidget);
      await tester.enterText(
          find.byKey(const ValueKey('fx-console-query')), 'exposure');
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-Exposure')));
      await tester.pump();
    }

    testWidgets('an effect dragged from Effects & presets lands where it drops',
        (tester) async {
      final p = withGraph();
      final read = seedRead(p.graph, p.state, const Offset(20, 40));
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        child: Column(children: [
          const Draggable<EffectDragData>(
            data: EffectDragData('exposure', 'Exposure'),
            hitTestBehavior: HitTestBehavior.opaque,
            feedback: SizedBox(width: 8, height: 8),
            child: SizedBox(
                key: ValueKey<String>('drag-source'), width: 60, height: 20),
          ),
          const Expanded(child: GraphPanelFrb()),
        ]),
      );
      await tester.tapAt(tester.getCenter(card(read)));
      await tester.pump();
      final was = p.graph.documentRevision();
      final from =
          tester.getTopLeft(find.byKey(const ValueKey<String>('drag-source')));

      await tester.drag(find.byKey(const ValueKey<String>('drag-source')),
          const Offset(400, 300),
          warnIfMissed: false);
      await tester.pumpAndSettle();

      final added = p.graph
          .getNodeGraph()
          .nodes
          .where((n) => n.matchName == 'exposure')
          .single
          .id;
      final canvas =
          tester.getTopLeft(find.byKey(const ValueKey('comp-graph-canvas')));
      expect(
          placeOf(p.graph, added),
          from + const Offset(400, 300) - canvas - panOf(tester, p.graph, read),
          reason: 'the box sits where it was let go');
      expect(
          p.graph
              .getNodeGraph()
              .wiring
              .edges
              .where((e) => e.from == read && e.to == added),
          hasLength(1),
          reason: 'Auto-wire put it after the picked box, as the console does');
      expect(p.graph.documentRevision(), was + 1, reason: 'one op');
    });

    testWidgets('a right-click, Tab and Shift+A each open the console',
        (tester) async {
      final p = withGraph();
      await mount(tester, p);
      addTearDown(() => lastKnownPointerPosition = null);
      final canvas =
          tester.getTopLeft(find.byKey(const ValueKey('comp-graph-canvas')));
      final boxes = p.graph.getNodeGraph().nodes.length;
      final pan = panOf(tester, p.graph, p.graph.getNodeGraph().wiring.output);

      const click = Offset(300, 200);
      await tester.tapAt(canvas + click, buttons: kSecondaryMouseButton);
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('graph-menu-add-node')));
      await tester.pump();
      await pickExposure(tester);
      expect(p.graph.getNodeGraph().nodes, hasLength(boxes + 1));
      expect(placeOf(p.graph, p.uiState.compGraphNode.value!.id), click - pan);

      await tester.tapAt(canvas + const Offset(600, 450));
      await tester.pump();
      const pointer = Offset(120, 380);
      lastKnownPointerPosition = canvas + pointer;
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      await pickExposure(tester);
      expect(p.graph.getNodeGraph().nodes, hasLength(boxes + 2));
      expect(
          placeOf(p.graph, p.uiState.compGraphNode.value!.id), pointer - pan);

      // Shift+A, Blender's add key.
      await tester.tapAt(canvas + const Offset(600, 450));
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      await pickExposure(tester);
      expect(p.graph.getNodeGraph().nodes, hasLength(boxes + 3));

      await tester.tapAt(canvas + const Offset(600, 450));
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(find.byKey(const ValueKey<String>('fx-console-bar')), findsNothing);
      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.requestSelectAll(), isTrue);
      await tester.pump();
      for (final node in p.graph.getNodeGraph().nodes) {
        expect(picked(tester, node.id), isTrue);
      }
    });

    testWidgets('copy and paste bring the boxes and their wire, fresh',
        (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(40, 40));
      final glow = seedFx(p.graph, 'glow', const Offset(300, 40));
      p.uiState.model.refresh();
      await mount(tester, p);
      addTearDown(() => lastKnownPointerPosition = null);
      await wire(tester, blur, 'output', glow, 'input');
      final before = p.graph.getNodeGraph();

      // Everything picked, the Output too: the Output is never copied.
      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.requestSelectAll(), isTrue);
      await tester.pump();
      expect(copySelectionFrb(p.uiState), isTrue);

      final canvas =
          tester.getTopLeft(find.byKey(const ValueKey('comp-graph-canvas')));
      final pan = panOf(tester, p.graph, blur);
      lastKnownPointerPosition = canvas + const Offset(100, 300);
      final was = p.graph.documentRevision();
      expect(await pasteSelectionFrb(p.state, p.uiState, p.graph, null), isTrue);
      await tester.pump();

      final after = p.graph.getNodeGraph();
      expect(after.nodes, hasLength(before.nodes.length + 2),
          reason: 'two boxes, and no second Output');
      expect(p.graph.documentRevision(), was + 1, reason: 'one op');
      final fresh = [
        for (final n in after.nodes)
          if (!before.nodes.any((b) => b.id == n.id)) n.id,
      ];
      expect(after.wiring.edges, hasLength(2));
      expect(
          after.wiring.edges
              .where((e) => fresh.contains(e.from) && fresh.contains(e.to)),
          hasLength(1),
          reason: 'the wire between them came along');
      expect(after.wiring.groups, isEmpty, reason: 'a paste is not a group');
      expect(placeOf(p.graph, fresh.first), const Offset(100, 300) - pan,
          reason: 'the copied corner lands at the pointer');
      expect(placeOf(p.graph, blur), const Offset(40, 40),
          reason: 'the originals are untouched');
      for (final id in fresh) {
        expect(picked(tester, id), isTrue, reason: 'the pasted boxes are picked');
      }
      expect(picked(tester, blur), isFalse);

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.graph.getNodeGraph().nodes, hasLength(before.nodes.length),
          reason: 'one undo step');
    });

    testWidgets('keys answer only on the canvas whose panel is active',
        (tester) async {
      final p = withGraph();
      final blur = seedFx(p.graph, 'blur', const Offset(40, 40));
      p.uiState.model.refresh();
      await mount(
        tester,
        p,
        size: const Size(1400, 600),
        child: const Row(children: [
          Expanded(child: GraphPanelFrb()),
          Expanded(child: TimelinePanelFrb()),
        ]),
      );
      expect(find.byType(CompGraphPanel), findsNWidgets(2));

      await tester.tapAt(tester.getCenter(card(blur).first));
      await tester.pump();
      expect(p.uiState.compGraphNode.value?.id, blur);

      p.uiState.activePane.value = Panel.timeline.pane();
      expect(copySelectionFrb(p.uiState), isFalse);
      expect(p.uiState.deleteClaim!(), isFalse,
          reason: 'nothing is picked on the Timeline\'s canvas');
      expect(p.uiState.requestSelectAll(), isTrue);
      await tester.pump();
      expect(picked(tester, blur, at: 1), isTrue,
          reason: 'Ctrl+A picked every box on the Timeline\'s canvas');

      p.uiState.activePane.value = Panel.graph.pane();
      expect(copySelectionFrb(p.uiState), isTrue);
      expect(p.uiState.deleteClaim!(), isTrue);
      await tester.pump();
      expect(p.graph.getNodeGraph().nodes.any((n) => n.id == blur), isFalse);
    });

  }, skip: !engineAvailable);
}
