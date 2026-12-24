import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_camera.dart';
import 'package:lumit_flutter/panels/viewer_menus.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/viewer_view.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  group('The camera under the view (frb)', () {
    test('Camera to view leaves an expression as it is', () {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final camera = comp.addCameraLayer();
      camera.setTransforms(props: [
        BridgeTransformProp.positionX
      ], values: [
        const BridgeScalar.expression(
            '100 + 1', BridgeExpressionLanguage.javaScript),
      ]);
      p.uiState.setSelectedComp(comp);
      p.uiState.model.refresh();
      p.uiState.setViewerView(ViewerView.free,
          viewId: p.uiState.views.active!.engineId);

      expect(cameraToView(p.state, p.uiState), isFalse);
      expect(camera.getInfo().transform.positionX,
          isA<BridgeScalar_Expression>());
    });

    test('at 23.976 the camera that starts on a frame is the one moved', () {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final was = comp.getSettings();
      comp.setSettings(
          settings: BridgeCompSettings(
              name: was.name,
              width: was.width,
              height: was.height,
              fpsNum: 24000,
              fpsDen: 1001,
              duration: was.duration,
              background: was.background,
              shutterAngle: was.shutterAngle,
              motionBlurSamples: was.motionBlurSamples,
              motionBlurLimit: was.motionBlurLimit));
      final second = comp.addCameraLayer();
      final first = comp.addCameraLayer();
      const zero = BridgeRational(num: 0, den: 1);
      for (final frame in [9, 17, 18, 19, 27]) {
        final cut = comp.timeOfFrame(frame: frame);
        first.setSpan(
            span: BridgeSpan(inPoint: zero, outPoint: cut, startOffset: zero));
        second.setSpan(
            span: BridgeSpan(
                inPoint: cut, outPoint: was.duration, startOffset: zero));
        p.uiState.setSelectedComp(comp);
        p.uiState.model.refresh();
        p.uiState.setViewerView(ViewerView.free,
            viewId: p.uiState.views.active!.engineId);
        p.uiState.playheadFrame.value = frame;
        final before = first.getInfo().transform;
        expect(cameraToView(p.state, p.uiState), isTrue);
        expect(first.getInfo().transform.positionZ, before.positionZ,
            reason: 'frame $frame');
      }
    });

    testWidgets('Copy time copies what the clock shows', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.setStartTimecode(start: const BridgeRational(num: 3600, den: 1));
      p.uiState.setSelectedComp(comp);
      p.uiState.model.refresh();
      String? copied;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform, (call) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String;
        }
        return null;
      });
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: Column(
            children: viewerClockRows(
                    p.uiState, comp.getSettings(), comp, (_) {}, () {})
                .take(1)
                .toList()),
      ));
      await tester.tap(find.byKey(const ValueKey('viewer-menu-copy-time')));
      await tester.pump();
      expect(copied, startsWith('01:00:00'));
    });
  }, skip: !engineAvailable);
}
