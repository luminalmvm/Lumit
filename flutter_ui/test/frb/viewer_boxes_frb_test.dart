import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart' show LumitState, LumitUiState;
import 'package:lumit_flutter/panels/shape_entries.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show shapeItemWith;
import 'package:lumit_flutter/panels/text_animator_rows_frb.dart'
    show freshTextAnimator;
import 'package:lumit_flutter/panels/text_animator_tools.dart'
    show writeTextAnimatorList;
import 'package:lumit_flutter/panels/viewer_anchor.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_puppet.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/text_keys.dart';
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
      gradientHighlight: _still0,
      gradientHighlightAngle: _still0,
      gradientStops: const [],
      gradientMixing: 0,
      combine: 0,
      hidden: false,
      fillHidden: false,
      strokeHidden: false,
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

      setPannedBehind(now, Offset.zero, comp: p.comp, frame: 60);
      p.uiState.model.refresh();
      await tester.pump();
      near(boxOf(tester, shape).corners.first, now.corners.first);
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

      setPannedBehind(was, const Offset(10, 10), comp: p.comp, frame: 0);
      p.uiState.model.refresh();
      await tester.pump();
      final now = boxOf(tester, layer);
      near(now.corners.first, was.corners.first);
      near(now.anchorScreen, was.map.toScreen(10, 10));
    });

  }, skip: !engineAvailable);
}
