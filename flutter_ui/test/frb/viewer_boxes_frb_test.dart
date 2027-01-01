import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart' show LumitState, LumitUiState;
import 'package:lumit_flutter/panels/layer_fit.dart' show fitRows, mapInComp;
import 'package:lumit_flutter/panels/shape_entries.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show ShapeValue, shapeItemWith;
import 'package:lumit_flutter/panels/text_animator_rows_frb.dart'
    show freshTextAnimator;
import 'package:lumit_flutter/panels/text_animator_tools.dart'
    show writeTextAnimatorList;
import 'package:lumit_flutter/panels/timeline_drop.dart';
import 'package:lumit_flutter/panels/viewer_anchor.dart';
import 'package:lumit_flutter/panels/viewer_item_drop.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_puppet.dart';
import 'package:lumit_flutter/panels/viewer_rotate.dart';
import 'package:lumit_flutter/panels/viewer_shape_layer.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/src/rust/api/text_keys.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

const _still0 = BridgeScalar.static_(0), _still100 = BridgeScalar.static_(100);

BridgeShapeItem _square() => BridgeShapeItem(
      id: UuidValue.fromString(const Uuid().v4()),
      name: 'Square',
      vertices: _corners(400),
      closed: true,
      fill: const BridgeColour(
          r: _still100, g: _still100, b: _still100, a: _still100),
      stroke: null,
      strokeWidth: _still0,
      opacity: _still100,
      dashes: const [],
      dashOffset: _still0,
      gradient: 0,
      gradientColour: null,
      gradientStartX: _still0,
      gradientStartY: _still0,
      gradientEndX: _still0,
      gradientEndY: _still0,
      gradientStartOpacity: _still100,
      gradientEndOpacity: _still100,
      gradientStartPosition: const BridgeScalar.static_(0),
      gradientEndPosition: _still100,
      gradientMidpoints: Float64List(0),
      gradientHighlight: _still0,
      gradientHighlightAngle: _still0,
      gradientStops: const [],
      gradientMixing: 0,
      combine: 0,
      hidden: false,
      fillHidden: false,
      strokeHidden: false,
      keepWidth: false,
      pathKeys: const [],
    );

List<BridgeVertex> _corners(double left) => [
      for (final (x, y) in [(0, 0), (200, 0), (200, 200), (0, 200)])
        BridgeVertex(
            x: left + x,
            y: 200.0 + y,
            tanInX: 0,
            tanInY: 0,
            tanOutX: 0,
            tanOutY: 0),
    ];

void main() {
  setUpAll(initEngineForTests);

  group('Boxes over the picture (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      p.uiState.model.refresh();
      await tester.pumpWidget(hostPanel(
        child: const ViewerPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(700, 500),
      ));
      await tester.pump();
    }

    LayerBox boxOf(WidgetTester tester, LayerReference layer) => tester
        .widget<ViewerGizmoLayer>(find.byType(ViewerGizmoLayer))
        .boxes
        .firstWhere((b) => b.id == layer.internallayerId);

    void near(Offset a, Offset b) {
      expect(a.dx, closeTo(b.dx, 0.05));
      expect(a.dy, closeTo(b.dy, 0.05));
    }

    Future<void> until(WidgetTester tester, bool Function() done) async {
      for (var round = 0; round < 100 && !done(); round++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 20)));
        await tester.pump();
      }
      expect(done(), isTrue);
    }

    testWidgets('what is dropped lands in the box shown under the pointer',
        (tester) async {
      final dir = Directory.systemTemp.createTempSync('lumit_drop');
      addTearDown(() => dir.deleteSync(recursive: true));
      final p = withComp();
      final model = File('${dir.path}/wall.obj')
        ..writeAsStringSync('v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nf 1 2 3 4\n');
      final inner = p.state.project!.newComposition(name: 'Inner');
      await mount(tester, p);
      final target =
          tester.widget<TimelineDropTarget>(find.byType(TimelineDropTarget));
      final at = tester.getCenter(find.byType(TimelineDropTarget)) +
          const Offset(30, 20);
      final drags = <Object>[
        CompDragData(inner, 'Inner'),
        TimelineFiles([model.path]),
      ];
      for (final data in drags) {
        target.onMove(DragTargetDetails(data: data, offset: at));
        List<Rect> shown() {
          final outline = tester
              .widgetList<CustomPaint>(find.byType(CustomPaint))
              .map((w) => w.foregroundPainter)
              .whereType<ItemDropOutline>()
              .single;
          return outline.boxes.on(outline.space);
        }

        await until(tester, () => shown().isNotEmpty);
        final box = shown().single;
        final before = p.comp.getLayers().length;
        target.onAcceptWithDetails(DragTargetDetails(data: data, offset: at));
        expect(shown(), isEmpty);
        await until(tester, () => p.comp.getLayers().length > before);
        p.uiState.model.refresh();
        await tester.pump();
        final layer = p.comp.getLayers().firstWhere((l) =>
            l.getInfo().name == (data is CompDragData ? 'Inner' : 'wall.obj'));
        final outline = boxOf(tester, layer).outline;
        near(outline[0], box.topLeft);
        near(outline[2], box.bottomRight);
      }

      File picture(String name) => File('${dir.path}/$name')
        ..writeAsBytesSync([...'P6\n4 2\n255\n'.codeUnits, ...List.filled(24, 9)]);
      final notes = File('${dir.path}/notes.pdf')..writeAsStringSync('no');
      final sizes = await tester.runAsync(() => p.comp.dropSizes(
              items: const [],
              paths: [
                picture('wide.ppm').path,
                notes.path,
                '${dir.path}/gone.png',
                dir.path,
                model.path
              ]));
      expect(sizes, hasLength(2));
      expect(sizes!.first, (4.0, 2.0));
      p.comp.addCameraLayer();
      final filmed = await tester.runAsync(
          () => p.comp.dropSizes(items: const [], paths: [model.path]));
      expect(filmed, isEmpty);

      p.uiState.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      await tester.pump();
      final cut =
          tester.widget<TimelineDropTarget>(find.byType(TimelineDropTarget));
      cut.onMove(
          DragTargetDetails(data: CompDragData(inner, 'Inner'), offset: at));
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 200)));
      await tester.pump();
      final outline = tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((w) => w.foregroundPainter)
          .whereType<ItemDropOutline>()
          .single;
      expect(outline.boxes.on(outline.space), isEmpty);
      await tester.pump(const Duration(seconds: 2));
    });

    testWidgets('a file dropped on what covers the Viewer stays off it',
        (tester) async {
      final dir = Directory.systemTemp.createTempSync('lumit_drop');
      addTearDown(() => dir.deleteSync(recursive: true));
      final p = withComp();
      final picture = File('${dir.path}/wide.ppm')
        ..writeAsBytesSync([...'P6\n4 2\n255\n'.codeUnits, ...List.filled(24, 9)]);
      p.uiState.model.refresh();
      await tester.pumpWidget(hostPanel(
        child: const Stack(children: [
          Positioned.fill(child: ViewerPanelFrb()),
          Positioned(
              left: 0,
              top: 0,
              bottom: 0,
              width: 200,
              child: ColoredBox(color: Color(0xff000000))),
        ]),
        state: p.state,
        uiState: p.uiState,
        size: const Size(700, 500),
      ));
      await tester.pump();
      Future<void> send(String method, Object? args) => TestDefaultBinaryMessengerBinding
          .instance.defaultBinaryMessenger
          .handlePlatformMessage(
              'desktop_drop',
              const StandardMethodCodec()
                  .encodeMethodCall(MethodCall(method, args)),
              (_) {});
      final view = tester.getRect(find.byType(ViewerPanelFrb));
      Future<void> drop(double x) async {
        await send('entered', [view.left + x, view.center.dy]);
        await send('updated', [view.left + x, view.center.dy + 1]);
        await send('performOperation', [picture.path]);
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 300)));
        await tester.pump();
      }

      await drop(100);
      expect(p.comp.getLayers(), isEmpty);
      await drop(400);
      await until(tester, () => p.comp.getLayers().isNotEmpty);
      expect(p.comp.getLayers().single.getInfo().name, 'wide.ppm');
    });

    testWidgets('a keyed shape takes its box and its children with it',
        (tester) async {
      final p = withComp();
      final item = _square();
      final shape = p.comp.addShapeLayer(name: 'Square', contents: [item]);
      final child = p.comp.addNullLayer()
        ..setParent(parent: shape.internallayerId, frame: 0);
      shape.toggleShapePathKey(
          id: item.id, time: p.comp.timeOfFrame(frame: 0));
      shape.setShapeContents(
          contents: shape.getShapeContents().withItem(
              item.id, (it) => shapeItemWith(it, vertices: _corners(900))),
          at: p.comp.timeOfFrame(frame: 60));
      await mount(tester, p);
      final was = boxOf(tester, shape), childWas = boxOf(tester, child);

      p.uiState.playheadFrame.value = 60;
      await tester.pump();
      final now = boxOf(tester, shape);
      final by = Offset(500 * now.map.viewScale, 0);
      near(now.corners.first, was.corners.first + by);
      near(boxOf(tester, child).corners.first, childWas.corners.first + by);
      for (final (x, seen) in [(1050.0, shape.internallayerId), (550.0, null)]) {
        expect(
            layerAtCompPoint(p.uiState, p.comp, p.comp.getModel().layers, p.comp.getSettings(), 60, Offset(x, 300))
                ?.layer
                .internallayerId,
            seen);
      }

      setPannedBehind(p.uiState, now, Offset.zero, comp: p.comp, frame: 60);
      p.uiState.model.refresh();
      await tester.pump();
      near(boxOf(tester, shape).corners.first, now.corners.first);
    });

    testWidgets("a picked fill's gradient drags from the picture",
        (tester) async {
      final p = withComp();
      final item = shapeItemWith(_square(),
          gradient: 1,
          gradientColour: _square().fill,
          gradientStartX: const BridgeScalar.static_(450),
          gradientStartY: const BridgeScalar.static_(320),
          gradientEndX: BridgeScalar.keyframed([
            BridgeKeyframe(
                time: p.comp.timeOfFrame(frame: 0),
                value: 540,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear())
          ]),
          gradientEndY: const BridgeScalar.static_(260));
      final shape = p.comp.addShapeLayer(name: 'Square', contents: [item]);
      final parent = p.comp.addNullLayer();
      shape.setParent(parent: parent.internallayerId, frame: 0);
      parent.setTransform(
          prop: BridgeTransformProp.rotation,
          value: const BridgeScalar.static_(20));
      p.uiState
        ..playheadFrame.value = 30
        ..setSelection([shape]);
      p.uiState.tools.snapping = false;
      await mount(tester, p);
      Finder mark(ShapeValue end) => find.byKey(ValueKey<String>(
          'viewer-fx-point-${shape.internallayerId}/${item.id}/${end.name}'));
      BridgeShapeItem now() => shape.getShapeContents().items.single;
      final row = '${shape.internallayerId}/contents/${item.id}';

      p.uiState.selectedProperties.value = ['$row/strokeColour'];
      await tester.pump();
      expect(mark(ShapeValue.gradientStartX), findsNothing);
      p.uiState.selectedProperties.value = ['$row/gradientStops'];
      await tester.pump();

      final map = boxOf(tester, shape).map;
      final stage = tester.getTopLeft(find.byType(ViewerGizmoLayer));
      Finder ring(int stop) => find.byKey(
          ValueKey<String>('viewer-ramp-stop-$row/gradientStops/$stop'));
      near(tester.getCenter(ring(0)), stage + map.toScreen(50, 120));
      near(tester.getCenter(ring(1)), stage + map.toScreen(140, 60));

      Future<TestGesture> pull(ShapeValue end) async {
        final way = tester.getCenter(ring(1)) - tester.getCenter(ring(0));
        final (at, out) = end == ShapeValue.gradientEndX
            ? (tester.getCenter(ring(1)), way)
            : (tester.getCenter(ring(0)), -way);
        final hand = await tester.startGesture(at + out / out.distance * 15,
            kind: PointerDeviceKind.mouse);
        for (var i = 0; i < 4; i++) {
          await hand.moveBy(const Offset(5, 3));
          await tester.pump();
        }
        return hand;
      }

      final from = tester.getCenter(ring(1));
      final to = map.layerOf(map.toScreen(140, 60) + const Offset(20, 12));
      final hand = await pull(ShapeValue.gradientEndX);
      near(tester.getCenter(ring(1)),
          from + const Offset(20, 12));
      await hand.up();
      await tester.pumpAndSettle();
      final keys = (now().gradientEndX as BridgeScalar_Keyframed).field0;
      expect(keys, hasLength(2), reason: 'a keyed half takes a key');
      expect(keys.last.value, closeTo(400 + to.dx, 0.05));
      expect((now().gradientEndY as BridgeScalar_Static).field0,
          closeTo(200 + to.dy, 0.05));
      p.state.project!.undo();
      expect(now().gradientEndX, item.gradientEndX);
      expect(now().gradientEndY, item.gradientEndY,
          reason: 'both halves are one undo step');

      p.uiState.model.refresh();
      await tester.pump();
      final dropped = await pull(ShapeValue.gradientStartX);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await dropped.moveBy(const Offset(9, 9));
      await dropped.up();
      await tester.pumpAndSettle();
      expect(now().gradientStartX, item.gradientStartX);
      near(tester.getCenter(ring(0)), stage + map.toScreen(50, 120));

      shape.setShapeContents(
          contents: shape.getShapeContents().withItem(
              item.id,
              (was) => shapeItemWith(was,
                  gradientStartX: const BridgeScalar.expression(
                      'thisComp.width - thisComp.width + 430',
                      BridgeExpressionLanguage.javaScript))),
          at: null);
      p.uiState.model.refresh();
      await tester.pump();
      near(tester.getCenter(ring(0)), stage + map.toScreen(30, 120));
    });

    testWidgets("a gradient's stops slide along its line, right to the ends",
        (tester) async {
      final p = withComp();
      const at = BridgeScalar.static_;
      final item = shapeItemWith(_square(),
          gradient: 1,
          gradientColour: _square().fill,
          gradientStartX: at(420),
          gradientStartY: at(220),
          gradientEndX: at(580),
          gradientEndY: at(300),
          gradientStops: [
            BridgeGradientStop(
                position: at(40),
                colour: _square().fill!,
                opacity: at(100),
                midpoint: 50),
          ]);
      final shape = p.comp.addShapeLayer(name: 'Square', contents: [item]);
      final id = '${shape.internallayerId}/contents/${item.id}/gradientStops';
      p.uiState.selectedProperties.value = [id];
      await mount(tester, p);
      BridgeShapeItem now() => shape.getShapeContents().items.single;
      double place() =>
          (now().gradientStops.single.position as BridgeScalar_Static).field0;
      Offset ring(int stop) => tester.getCenter(
          find.byKey(ValueKey<String>('viewer-ramp-stop-$id/$stop')));
      final start = ring(0), end = ring(1);
      near(ring(2), Offset.lerp(start, end, 0.4)!);

      Future<TestGesture> pull(int stop, Offset to) async {
        final from = ring(stop);
        final hand = await tester.startGesture(from,
            kind: PointerDeviceKind.mouse);
        for (final k in [0.3, 0.6, 1.0]) {
          await hand.moveTo(Offset.lerp(from, to, k)!);
          await tester.pump();
        }
        return hand;
      }

      final hand = await pull(2, end + const Offset(30, 40));
      near(ring(2), end);
      expect(p.uiState.rampInHand.value?.ramp?.between.single.position, 100);
      expect(place(), 40, reason: 'nothing is written while it slides');
      await hand.up();
      await tester.pumpAndSettle();
      expect(place(), 100);
      p.state.project!.undo();
      expect(place(), 40, reason: 'one step to undo');
      p.uiState.model.refresh();
      await tester.pump();

      final gone = await pull(2, start);
      near(ring(2), start);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await gone.up();
      await tester.pumpAndSettle();
      expect(place(), 40);
      near(ring(2), Offset.lerp(start, end, 0.4)!);

      await (await pull(0, Offset.lerp(start, end, 0.25)!)).up();
      await tester.pumpAndSettle();
      expect((now().gradientStartPosition as BridgeScalar_Static).field0,
          closeTo(25, 0.1));
      expect(now().gradientStartX, item.gradientStartX,
          reason: 'the line stays where it is');

      shape.setShapeContents(
          contents: shape
              .getShapeContents()
              .withItem(item.id, (was) => shapeItemWith(was, gradient: 4)),
          at: null);
      p.uiState.model.refresh();
      await tester.pump();
      expect(find.byKey(ValueKey<String>('viewer-ramp-stop-$id/0')),
          findsNothing);
    });

    testWidgets('a widening outline keeps the box round the picture',
        (tester) async {
      final p = withComp();
      BridgeKeyframe key(int frame, double value) => BridgeKeyframe(
          time: p.comp.timeOfFrame(frame: frame),
          value: value,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear());
      final item = _square();
      final shape = p.comp.addShapeLayer(name: 'Square', contents: [
        shapeItemWith(item,
            stroke: item.fill,
            value: ShapeValue.strokeWidth,
            to: BridgeScalar.keyframed([key(0, 0), key(60, 100)]))
      ]);
      await mount(tester, p);
      final was = boxOf(tester, shape);

      p.uiState.playheadFrame.value = 60;
      await tester.pump();
      final now = boxOf(tester, shape);
      final by = Offset(50 * now.map.viewScale, 50 * now.map.viewScale);
      near(now.corners.first, was.corners.first - by);

      final entry = p.uiState.model.heldLayers.single;
      near(mapInComp(entry, p.uiState, p.comp).toScreen(0, 0),
          const Offset(350, 150));
    });

    testWidgets('moving the anchor of counted words leaves them where they are',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addTextLayer();
      final document = layer.getText()!;
      layer.setText(
          document: document.copyWith(
              paragraph: document.paragraph.copyWith(align: BridgeTextAlign.right),
              number: const BridgeTextNumber(
                  value: BridgeScalar.static_(123456789),
                  decimals: 0,
                  prefix: '',
                  suffix: '',
                  separator: false,
                  format: BridgeNumberFormat.number,
                  rateNum: 24,
                  rateDen: 1)));
      await mount(tester, p);
      final was = boxOf(tester, layer);

      setPannedBehind(p.uiState, was, const Offset(10, 10), comp: p.comp, frame: 0);
      p.uiState.model.refresh();
      await tester.pump();
      final now = boxOf(tester, layer);
      near(now.corners.first, was.corners.first);
      near(now.anchorScreen, was.map.toScreen(10, 10));
    });

    testWidgets('a bend pin turns on from where its keys have it',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      final keyed = BridgeScalar.keyframed([
        BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: 0),
            value: 90,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear())
      ]);
      layer.setPuppet(
          puppet: BridgePuppet(
              referenceTime: p.comp.timeOfFrame(frame: 0),
              density: 10,
              expansion: 8,
              pins: [
            BridgePuppetPin(
                id: UuidValue.fromString(const Uuid().v4()),
                name: 'Bend 1',
                kind: BridgePuppetPinKind.bend,
                x: const BridgeScalar.static_(400),
                y: const BridgeScalar.static_(300),
                rotation: keyed,
                scale: _still100,
                amount: _still0,
                extent: 0),
          ]));
      p.uiState
        ..setSelection([layer])
        ..tools.select(ToolMode.puppetBend);
      await mount(tester, p);
      final view = find.byType(ViewerPuppetLayer);
      final map = tester.widget<ViewerPuppetLayer>(view).boxes.single.map;
      final pin = tester.getTopLeft(view) + map.toScreen(400, 300);
      final drag = await tester.startGesture(pin + const Offset(4, 0));
      for (final to in const [Offset(40, 0), Offset(40, 5), Offset(40, 10)]) {
        await drag.moveTo(pin + to);
        await tester.pump();
      }
      await drag.up();
      await tester.pump();
      final turned = layer.getPuppet()!.pins.single.rotation;
      final value = (turned as BridgeScalar_Keyframed).field0.single.value;
      expect(value, inInclusiveRange(95, 115));
    });

    testWidgets("a range handle follows words turned on their side",
        (tester) async {
      final p = withComp();
      final layer = p.comp.addTextLayer();
      layer.setTransform(
          prop: BridgeTransformProp.rotation,
          value: const BridgeScalar.static_(90));
      writeTextAnimatorList(layer, [freshTextAnimator('A')]);
      p.uiState.setSelection([layer]);
      await mount(tester, p);
      double end() => switch (layer.getText()!.animators.single.selector.end) {
            BridgeScalar_Static(:final field0) => field0,
            _ => double.nan,
          };
      final was = end();
      final handle = find.byKey(const ValueKey('viewer-range-0-0-end'));
      final drag = await tester.startGesture(tester.getCenter(handle),
          kind: PointerDeviceKind.mouse);
      for (var i = 0; i < 6; i++) {
        await drag.moveBy(const Offset(0, -3));
        await tester.pump();
      }
      await drag.up();
      await tester.pump();
      expect(end(), lessThan(was - 1));
    });

    testWidgets('a parent picked with its child moves it once and fits both',
        (tester) async {
      final p = withComp();
      final under = p.comp.addSolidLayer();
      final child = p.comp.addSolidLayer();
      for (final prop in [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY
      ]) {
        under.setTransform(prop: prop, value: const BridgeScalar.static_(25));
      }
      child.setParent(parent: under.internallayerId, frame: 0);
      p.uiState.setSelection([child, under]);
      await mount(tester, p);
      p.uiState.activePane.value = Panel.viewer.pane();
      final still = child.getTransform().positionX;
      final was = under.getTransform().positionX as BridgeScalar_Static;
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pump();
      expect(child.getTransform().positionX, still);
      expect(under.getTransform().positionX,
          BridgeScalar.static_(was.field0 + 1));

      p.uiState.model.refresh();
      fitRows(p.state, p.uiState)[1].onPressed!();
      p.uiState.model.refresh();
      final size = p.comp.getSize();
      for (final entry in p.uiState.model.layers) {
        final map = mapInComp(entry, p.uiState, p.comp);
        near(map.toScreen(0, 0), Offset.zero);
        near(map.toScreen(size.width.toDouble(), size.height.toDouble()),
            Offset(size.width.toDouble(), size.height.toDouble()));
      }
    });

    testWidgets('what is off the picture gives way to what is on it',
        (tester) async {
      final p = withComp();
      final [late, early] = [
        for (final (from, to) in [(60, 120), (0, 60)])
          p.comp.addSolidLayer()
            ..setSpan(
                span: BridgeSpan(
                    inPoint: p.comp.timeOfFrame(frame: from),
                    outPoint: p.comp.timeOfFrame(frame: to),
                    startOffset: p.comp.timeOfFrame(frame: 0)))
            ..addEffect(name: 'camera_track')
      ];
      await mount(tester, p);
      Finder points(LayerReference layer) => find.byKey(
          ValueKey<String>('viewer-track-${layer.internallayerId}'));
      expect(points(early), findsOneWidget);
      p.uiState.playheadFrame.value = 90;
      await tester.pumpAndSettle();
      expect(points(late), findsOneWidget);
      p.uiState.setSelection([early]);
      await tester.pumpAndSettle();
      expect(points(early), findsOneWidget);

      final boxes = tester
          .widget<ViewerGizmoLayer>(find.byType(ViewerGizmoLayer))
          .boxes;
      final box = boxOf(tester, late);
      final middle = (box.corners.first + box.corners[2]) / 2;
      expect(layerToDragAt(boxes, middle, {early.internallayerId})?.id,
          late.internallayerId);
    });

    testWidgets('a turn follows the pointer under a flipped parent',
        (tester) async {
      final p = withComp();
      final under = p.comp.addNullLayer();
      final layer = p.comp.addSolidLayer()
        ..setParent(parent: under.internallayerId, frame: 0);
      under.setTransform(
          prop: BridgeTransformProp.scaleX,
          value: const BridgeScalar.static_(-100));
      p.uiState
        ..setSelection([layer])
        ..tools.select(ToolMode.rotate);
      await mount(tester, p);
      double turned() =>
          (layer.getTransform().rotation as BridgeScalar_Static).field0;
      Future<void> drag(Type on, Offset at, List<Offset> to,
          {bool escape = false}) async {
        final view = tester.getTopLeft(find.byType(on));
        final hand = await tester.startGesture(view + at + to.first,
            kind: PointerDeviceKind.mouse);
        for (final by in to.skip(1)) {
          await hand.moveTo(view + at + by);
          await tester.pump();
        }
        if (escape) {
          await tester.sendKeyEvent(LogicalKeyboardKey.escape);
          await hand.moveTo(view + at + to.last + const Offset(3, 3));
          await tester.pump();
        }
        await hand.up();
        await tester.pump();
        p.uiState.model.refresh();
        await tester.pump();
      }

      final pin = boxOf(tester, layer).anchorScreen;
      const quarter = [Offset(60, 0), Offset(50, 50), Offset(0, 60)];
      await drag(ViewerRotateLayer, pin, quarter);
      expect(turned(), closeTo(-90, 0.5));
      await drag(ViewerRotateLayer, pin, quarter, escape: true);
      expect(turned(), closeTo(-90, 0.5));

      p.uiState.tools.select(ToolMode.select);
      await tester.pump();
      final was = layer.getTransform().positionX;
      const across = [Offset(30, 30), Offset(60, 30), Offset(90, 30)];
      await drag(ViewerGizmoLayer, pin, across, escape: true);
      expect(layer.getTransform().positionX, was);
      await drag(ViewerGizmoLayer, pin, across);
      expect(layer.getTransform().positionX, isNot(was));
    });

    testWidgets('a full-size shape on a turned layer is a mask its own size',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer()
        ..setTransform(
            prop: BridgeTransformProp.rotation,
            value: const BridgeScalar.static_(30));
      p.uiState
        ..setSelection([layer])
        ..tools.select(ToolMode.shapeRectangle);
      await mount(tester, p);
      p.uiState.tools.makeFullShape();
      await tester.pump();
      final points = layer.getMasks().single.vertices;
      final across = points.map((v) => v.x).toList()..sort();
      final down = points.map((v) => v.y).toList()..sort();
      final size = boxOf(tester, layer).bounds;
      expect(across.last - across.first, closeTo(size.width, 0.5));
      expect(down.last - down.first, closeTo(size.height, 0.5));
    });

    testWidgets('a shape is drawn on a shape layer with no art, and not once'
        ' Escape is pressed', (tester) async {
      final p = withComp();
      final layer = p.comp.addShapeLayer(name: 'Shape', contents: [_square()])
        ..setShapeContents(contents: const []);
      p.uiState
        ..setSelection([layer])
        ..tools.select(ToolMode.shapeRectangle);
      await mount(tester, p);
      final view = tester.getTopLeft(find.byType(ViewerShapeLayer));
      Future<void> draw(Offset from, Offset to, {bool escape = false}) async {
        final hand = await tester.startGesture(view + from,
            kind: PointerDeviceKind.mouse);
        await hand.moveTo(view + from + (to - from) / 2);
        await tester.pump();
        if (escape) await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await hand.moveTo(view + to);
        await tester.pump();
        await hand.up();
        await tester.pump();
        p.uiState.model.refresh();
        await tester.pump();
      }

      const from = Offset(300, 180), to = Offset(400, 260);
      await draw(from, to, escape: true);
      expect(layer.getShapeContents(), isEmpty);
      await draw(from, to);
      expect(layer.getMasks(), isEmpty);
      expect(layer.getShapeContents(), hasLength(1));
      final box = boxOf(tester, layer);
      final corner = box.map.toScreen(box.bounds.width, box.bounds.height);
      expect((box.map.toScreen(0, 0) - from).distance, lessThan(1));
      expect((corner - to).distance, lessThan(1));

      p.uiState.tools.select(ToolMode.anchor);
      await tester.pump();
      final was = layer.getTransform();
      await draw(from + const Offset(20, 20), to, escape: true);
      expect(layer.getTransform().anchorX, was.anchorX);
      await draw(from + const Offset(20, 20), to);
      expect(layer.getTransform().anchorX, isNot(was.anchorX));
    });

    testWidgets('a path stays on the layer it was begun on', (tester) async {
      final p = withComp();
      final other = p.comp.addSolidLayer();
      final layer = p.comp.addSolidLayer();
      p.uiState.setSelection([layer]);
      p.uiState.tools.select(ToolMode.pen);
      await mount(tester, p);
      final middle = tester.getCenter(find.byType(ViewerGizmoLayer));
      for (final by in [const Offset(-40, 0), const Offset(40, 0)]) {
        await tester.tapAt(middle + by);
        await tester.pump(const Duration(seconds: 1));
      }
      p.uiState.setSelection([other]);
      await tester.pump();
      for (final key in p.uiState.penKeys.toList()) {
        key(const KeyDownEvent(
            physicalKey: PhysicalKeyboardKey.enter,
            logicalKey: LogicalKeyboardKey.enter,
            timeStamp: Duration.zero));
      }
      await tester.pump();
      expect(other.getMasks(), isEmpty);
      expect(layer.getMasks().single.vertices, hasLength(2));
    });
  }, skip: !engineAvailable);
}
