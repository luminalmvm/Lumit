// Layer ▸ Camera settings (docs/impl/camera.md §9).
//
// Two things are worth holding here. A preset is a focal length and the
// document holds a zoom, so picking one has to land the zoom the engine's own
// lens arithmetic gives - anything worked out a second time in Dart would drift
// from what the renderer draws. And the window writes when its button is
// pressed and at no other time: one settings op, one transform batch for the
// still numbers that moved, and nothing at all from Cancel.
//
// It lives beside the other engine-backed tests rather than in `test/` proper
// because it needs a real `LayerReference` to write through; there is nothing
// to substitute for one.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/camera_settings_dialog.dart';
import 'package:lumit_flutter/shell/light_settings_dialog.dart';
import 'package:lumit_flutter/shell/model_settings_dialog.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/place.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/theme/theme.dart' show ThemeShape;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  for (final shape in ThemeShape.values) {
    testWidgets('cancelling Model settings keeps an import in ${shape.name}',
        (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newComposition(name: 'Scene');
      final layer = comp.placeItems(items: [
        ItemReference.footage(project.importFootage(path: 'shape.obj')),
      ], placement: const BridgeLayerPlacement()).single;
      final settings = layer.getModelSettings()!;
      const host = ValueKey('scene');
      await tester.pumpWidget(hostPanel(
          child: const SizedBox(key: host),
          state: p.state,
          uiState: p.uiState,
          shape: shape));
      showModelSettingsFrb(
          context: tester.element(find.byKey(host)), layer: layer);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('model-fit')));
      await tester.pumpAndSettle();
      final imported = project.importFootage(path: 'other.mov');
      await tester.tap(find.byKey(const ValueKey('model-cancel')));
      await tester.pumpAndSettle();
      expect(layer.getModelSettings(), settings);
      expect(imported.filePath(), endsWith('other.mov'));

      showModelSettingsFrb(
          context: tester.element(find.byKey(host)), layer: layer);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('model-fit')));
      await tester.tap(find.byKey(const ValueKey('model-ok')));
      await tester.pumpAndSettle();
      expect(layer.getModelSettings()!.fit, !settings.fit);
      project.undo();
      expect(layer.getModelSettings(), settings);
      expect(imported.filePath(), endsWith('other.mov'));
    });
  }

  group('the camera settings window', () {
    ({
      LayerReference layer,
      double width,
      Widget host,
    }) withCamera(({LumitState state, LumitUiState uiState}) p) {
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addCameraLayer();
      final width = comp.getSettings().width.toDouble();
      return (
        layer: layer,
        width: width,
        host: Builder(
          builder: (context) => GestureDetector(
            key: const ValueKey('open'),
            behavior: HitTestBehavior.opaque,
            onTap: () => showCameraSettingsFrb(
              context: context,
              layer: layer,
              settings: layer.getCameraSettings()!,
              channels: layer.getTransform().camera!,
              compWidth: width,
            ),
            child: const SizedBox(width: 200, height: 40),
          ),
        ),
      );
    }

    testWidgets('picking a preset writes the zoom that focal length means',
        (tester) async {
      tester.view.physicalSize = const Size(800, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final p = freshProject();
      final camera = withCamera(p);

      await tester.pumpWidget(hostPanel(
          child: camera.host, state: p.state, uiState: p.uiState));
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const ValueKey('camera-preset')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('135 mm').last);
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const ValueKey('camera-apply')));
      await tester.pumpAndSettle();

      final film = camera.layer.getCameraSettings()!.filmSizeMm;
      final wanted = cameraZoomForFocal(
          focalMm: 135, filmMm: film, compW: camera.width);
      final zoom = camera.layer.getTransform().camera!.zoom;
      expect(stillValue(zoom), closeTo(wanted, 0.001),
          reason: 'the lens maths is the engine\'s, not a second copy of it');

      p.state.project!.undo();
      expect(stillValue(camera.layer.getTransform().camera!.zoom),
          isNot(closeTo(wanted, 0.001)));
      p.state.project!.undo();
      expect(() => camera.layer.getTransform(), throwsA(anything));
    });

    testWidgets('an animated channel says so and is left alone', (tester) async {
      tester.view.physicalSize = const Size(800, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final p = freshProject();
      final camera = withCamera(p);
      camera.layer.setTransform(
        prop: BridgeTransformProp.zoom,
        value: const BridgeScalar.keyframed([
          BridgeKeyframe(
            time: BridgeRational(num: 0, den: 1),
            value: 900,
            interpIn: BridgeSideInterp.linear(),
            interpOut: BridgeSideInterp.linear(),
          ),
        ]),
      );
      final keyed = camera.layer.getTransform().camera!.zoom;

      await tester.pumpWidget(hostPanel(
          child: camera.host, state: p.state, uiState: p.uiState));
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('camera-zoom')), findsNothing);
      expect(find.byKey(const ValueKey('camera-zoom-animated')), findsOneWidget,
          reason: 'a still number typed over a curve would delete it');

      await tester.tap(find.byKey(const ValueKey('camera-apply')));
      await tester.pumpAndSettle();

      expect(camera.layer.getTransform().camera!.zoom, keyed);
    });

    testWidgets('a new environment takes the picture picked for it',
        (tester) async {
      tester.view.physicalSize = const Size(800, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final p = freshProject();
      late CompositionReference comp;
      await tester.pumpWidget(hostPanel(
          child: Builder(
              builder: (context) => GestureDetector(
                  key: const ValueKey('open'),
                  behavior: HitTestBehavior.opaque,
                  onTap: () => newLightFrb(context: context, comp: comp),
                  child: const SizedBox(width: 200, height: 40))),
          state: p.state,
          uiState: p.uiState));
      for (final name in ['One', 'Two']) {
        comp = p.state.project!.newComposition(name: name);
        final sky = comp.addPrecompLayer(
            comp: p.state.project!.newComposition(name: '$name sky'));
        p.uiState.setSelectedComp(comp);
        p.uiState.setSelection([sky]);
        await tester.tap(find.byKey(const ValueKey('open')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const ValueKey('light-apply')));
        await tester.pumpAndSettle();
        final light = comp
            .getModel()
            .layers
            .firstWhere((e) => e.info.light != null)
            .info
            .light!;
        expect(light.source, sky.internallayerId, reason: name);
      }
    });
  }, skip: !engineAvailable);
}
