
import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/state/effect_target.dart';
import 'package:lumit_flutter/state/clipboard.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show clipFoldPrefix, effectPath;
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart'
    show CutTimelinePanelFrb;
import 'package:lumit_flutter/panels/fx_section.dart'
    show FxDropZone, FxQuiet, FxSection;
import 'package:lumit_flutter/panels/effect_param_row_frb.dart'
    show
        effectLabelOf,
        logSliderTravel,
        logSliderUsable,
        logSliderValue,
        EffectParamRowFrb;
import 'package:lumit_flutter/state/dropper.dart' show DropperSample;
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart' show DragValueField;
import 'package:lumit_flutter/widgets/dashed_outline.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/colour.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:uuid/uuid.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'package:lumit_flutter/state/dock.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Effect controls (frb)', () {
    /// A section or parameter-group heading, by the words in it.
    ///
    /// Every container label in the panel is a kicker (docs/15 §7.1) and a
    /// kicker is cased **on the way to the screen**, so the schema label and
    /// the arb string both stay sentence case. Studio draws them as written.
    Finder heading(String label) => find.text(label);

    ({LumitState state, LumitUiState uiState, LayerReference layer})
        withLayer() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      comp.addFootageLayer(footage: footage);
      final layer = comp.getLayers().single;
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      return (state: p.state, uiState: p.uiState, layer: layer);
    }

    Future<void> mount(
      WidgetTester tester,
      ({LumitState state, LumitUiState uiState, LayerReference layer}) p, {
      // The Transform card is off by default; the rows it holds are
      // still this panel's to test, so the tests that want them ask for it
      // exactly as a user would.
      bool transform = true,
      DensityTokens density = DensityTokens.regular,
      ThemeShape shape = ThemeShape.studio,
    }) async {
      p.uiState.workspace.interface.transformInEffectControls = transform;
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state,
        uiState: p.uiState,
        density: density,
        shape: shape,
      ));
      await tester.pump();
    }

    Future<void> openCompositing(WidgetTester tester, UuidValue id) async {
      await tester.tapAt(
        tester.getCenter(find.byKey(ValueKey<String>('fx-twirl-$id'))) +
            const Offset(40, 0),
        buttons: kSecondaryButton,
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey<String>('fx-menu-compositing-$id')));
      await tester.pumpAndSettle();
    }

    testWidgets('Add effect commits one, and it appears as a card',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      expect(find.byKey(const ValueKey('fx-empty-add')), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('fx-add')));
      await tester.pumpAndSettle();
      expect(find.text('Gaussian blur'), findsNothing,
          reason: 'the effects wait behind their category');
      await tester.tap(find.byKey(const ValueKey('fx-category-blur_sharpen')));
      await tester.pumpAndSettle();
      expect(find.text('Gaussian blur'), findsOneWidget);
      await tester.tap(find.text('Gaussian blur'));
      await tester.pumpAndSettle();

      expect(p.layer.getEffects(), hasLength(1),
          reason: 'the menu reached the document');
      expect(heading('Gaussian blur'), findsOneWidget,
          reason: 'the card is titled by label, not by match name');
      expect(find.text('Radius'), findsOneWidget,
          reason: 'a row per declared parameter, labelled from the schema');
    });

    for (final clear in [false, true]) {
      testWidgets('a typed value stays on the clip that owned the field (clear: $clear)',
          (tester) async {
        final p = withLayer();
        final layer = p.layer;
        final ui = p.uiState;
        layer.cutClipAt(frame: 40);
        final clips = layer.getClips();
        ui.model.refresh();
        ui.selectTimelineClip(layer, clips.first.id);
        ui.activePane.value = Panel.effectControls.pane();
        await mount(tester, p);
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const ValueKey('tf-opacity')));
        await tester.pump();
        await tester.enterText(find.byType(EditableText).first, '40');
        if (clear) ui.clearTimelineClips();
        ui.selectTimelineClip(layer, clips.last.id);
        await tester.pumpAndSettle();
        FocusManager.instance.primaryFocus?.unfocus();
        await tester.pumpAndSettle();
        expect(
          layer.getClips().map((c) => c.placementTransform!.transform.opacity),
          [const BridgeScalar.static_(40), const BridgeScalar.static_(100)],
        );
      });
    }

    testWidgets('group headings read in the language in use', (tester) async {
      tester.view.physicalSize = const Size(900, 3000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final p = withLayer();
      useLocale(const Locale('de'));
      addTearDown(() => useLocale(const Locale('en')));
      p.layer.addEffect(name: 'glow');
      p.uiState.model.refresh();
      await mount(tester, p);
      expect(find.text(l10n.fxChromaticAberration), findsOneWidget);
      expect(find.text('Chromatic aberration'), findsNothing);
    });

    testWidgets('a locked layer can be read and folded but not changed',
        (tester) async {
      tester.view.physicalSize = const Size(900, 3000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      p.layer.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      p.uiState.model.refresh();
      final id = p.layer.getEffects().single.id();
      await mount(tester, p);
      final revision = p.uiState.model.heldRevision;

      final fields = find.byType(DragValueField);
      expect(fields, findsAtLeastNWidgets(3));
      for (var i = 0; i < fields.evaluate().length; i++) {
        await tester.drag(fields.at(i), const Offset(40, 0),
            warnIfMissed: false);
        await tester.pump();
        expect(tester.takeException(), isNull, reason: 'field $i');
      }
      p.uiState.model.refresh();
      expect(p.uiState.model.heldRevision, revision);

      final radius = find.text('Radius').hitTestable();
      expect(find.text('Radius'), findsOneWidget);
      expect(radius, findsNothing);
      await tester.tap(find.byKey(ValueKey<String>('fx-twirl-$id')));
      await tester.pumpAndSettle();
      expect(find.text('Radius'), findsNothing);
    });

    testWidgets('clip and layer effects keep their owner through selection, paste and undo',
        (tester) async {
      final p = withLayer();
      final layer = p.layer;
      final ui = p.uiState;
      final project = p.state.project!;
      layer.cutClipAt(frame: 40);
      final first = layer.getClips().first.id;
      final last = layer.getClips().last.id;
      layer.addEffect(name: 'blur');
      layer.addClipEffect(clip: first, name: 'blur');
      layer.addClipEffect(clip: last, name: 'invert');
      final layerBlur = layer.getEffects().single.id();
      final clipBlur = layer.getClips().first.effects.single.id;
      final invert = layer.getClips().last.effects.single.id;
      List<UuidValue> inClip(UuidValue id) =>
          [for (final fx in layer.getClipEffects(clip: id, onCompClock: false)) fx.id()];
      ui.model.refresh();
      final revision = ui.model.heldRevision;
      final index = ui.model.placement(first.toString())!.clip;
      expect(index.effects.single.id, clipBlur);
      expect(index.controlsLoaded, isFalse);
      ui.selectTimelineClip(layer, first);
      expect(ui.model.heldRevision, revision);
      final edit = ui.model.placement(first.toString())!.clip;
      expect(edit.controlsLoaded, isTrue);
      expect(edit.effects.single.values.map((p) => (p.id, p.value)),
            layer.getClips().first.effects.single.values.map((p) => (p.id, p.value)));
      expect(ui.model.placement(last.toString())!.clip.effects.single.id, invert);
      ui.activePane.value = Panel.effectControls.pane();
      await mount(tester, p, transform: false);
      expect(find.byKey(const ValueKey('fx-clip-ground')), findsOneWidget);
      expect(find.byKey(ValueKey('fx-twirl-$layerBlur')), findsNothing);
      await tester.tap(heading('Gaussian blur'));
      await tester.pumpAndSettle();
      expect(ui.selectedEffectTarget, (layer: layer, clip: first));
      expect(ui.selectedEffects.value, [clipBlur]);
      expect(copySelectionFrb(ui), isTrue);
      expect(duplicateSelectionFrb(p.state, ui), isTrue);
      expect(inClip(first), hasLength(2));
      expect(inClip(last), [invert]);
      expect(layer.getEffects().single.id(), layerBlur);
      project.undo();
      ui.model.refresh();
      expect(inClip(first), [clipBlur]);

      ui.selectTimelineClip(layer, last);
      await tester.pumpAndSettle();
      expect(find.byKey(ValueKey('fx-twirl-$invert')), findsOneWidget);
      expect(find.byKey(ValueKey('fx-twirl-$clipBlur')), findsNothing);
      expect(ui.pasteClaim!.call(), isTrue);
      expect(inClip(last), hasLength(2));
      final menuContext = tester.element(find.byType(EffectControlsPanelFrb));
      final menu = lumitMenus(menuContext, p.state).firstWhere((m) => m.title == 'Effect');
      menu.items().singleWhere((m) => m.action == 'effect.remove.all').onPressed!();
      expect(inClip(last), isEmpty);
      expect(inClip(first), [clipBlur]);
      expect(layer.getEffects().single.id(), layerBlur);
      project.undo();
      ui.model.refresh();
      expect(inClip(last), hasLength(2));

      ui.setSelection([layer]);
      await tester.pumpAndSettle();
      expect(find.byKey(ValueKey('fx-twirl-$layerBlur')), findsOneWidget);
      expect(find.byKey(ValueKey('fx-twirl-$clipBlur')), findsNothing);
      ui.selectTimelineClips({first.toString(), last.toString()});
      await tester.pumpAndSettle();
      expect(find.text('2 clips selected'), findsOneWidget);
      expect(find.byKey(ValueKey('fx-twirl-$layerBlur')), findsNothing);
      addEffectToLayers(p.state, ui, [layer], 'blur');
      expect(inClip(first), hasLength(2));
      expect(inClip(last), hasLength(3));
      expect(layer.getEffects().single.id(), layerBlur);
      project.undo();
      expect(inClip(first), [clipBlur]);
      expect(inClip(last), hasLength(2));
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('clicking an effect name picks it, and Shift takes the run',
        (tester) async {
      final p = withLayer();
      for (final name in ['blur', 'invert', 'vignette']) {
        p.layer.addEffect(name: name);
      }
      await mount(tester, p);
      final stack = p.layer.getEffects();

      await tester.tap(heading(effectLabelOf(stack.first.name())));
      await tester.pumpAndSettle();
      expect(p.uiState.selectedEffects.value, [stack.first.id()]);

      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tap(heading(effectLabelOf(stack[2].name())));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pumpAndSettle();
      expect(p.uiState.selectedEffects.value, [for (final e in stack) e.id()],
          reason: 'Shift extended the pick down the stack, in stack order');

      expect(copySelectionFrb(p.uiState), isTrue);
      expect(p.uiState.clipboard.kind, ClipboardKind.effects);
      final bare = p.uiState.selectedComp!.addSolidLayer();
      bare.pasteEffects(text: p.uiState.clipboard.text!, atFrame: 0);
      expect(bare.getEffects(), hasLength(3));
    });

    testWidgets('a selection made in the Viewer switches the panel to it',
        (tester) async {
      // The Viewer picks a layer by calling `setSelection` on the shell — it
      // never goes through the Timeline — so this panel must follow the shell,
      // not the panel that happens to be next to it.
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      final other = p.uiState.selectedComp!.addSolidLayer();
      // Vignette, not Invert: every matte row draws the word "Invert", so the
      // effect of that name is no longer a unique bit of text.
      other.addEffect(name: 'vignette');
      await mount(tester, p);
      expect(heading('Gaussian blur'), findsOneWidget);

      p.uiState.setSelection([other]);
      await tester.pump();

      expect(heading('Vignette'), findsOneWidget,
          reason: "the panel shows the newly selected layer's stack");
      expect(heading('Gaussian blur'), findsNothing,
          reason: 'and not the one it was showing before');
    });

    testWidgets('a layer of the project before is not kept after a swap',
        (tester) async {
      // With nothing selected the panel goes on showing the layer it last
      // drew. After another project takes this one's place that layer is the
      // old project's, and its rows asked the engine about it as they were
      // built, which threw.
      final p = withLayer();
      await mount(tester, p);
      await tester.runAsync(() => p.state.newProject(ask: false));
      p.uiState.setSelectedComp(p.state.project!.newComposition(name: 'Next'));
      await tester.pump();

      expect(tester.takeException(), isNull);
      expect(find.byType(EffectParamRowFrb), findsNothing);
    });

    testWidgets('the enable switch and remove both reach the document',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      p.layer.addEffect(name: 'sharpen');
      await mount(tester, p);

      final first = p.layer.getEffects().first;
      expect(first.enabled(), isTrue);

      await tester
          .tap(find.byKey(ValueKey<String>('fx-enabled-${first.id()}')));
      await tester.pump();
      expect(p.layer.getEffects().first.enabled(), isFalse,
          reason: 'bypassing an effect is a document edit, not a view state');

      // **Bypassed draws as a dashed outline, not a dimmed row** (docs/15 §5).
      // The rows stop answering the pointer, but nothing fades: the reason to
      // look at a bypassed effect is to read what it is set to.
      expect(find.byType(DashedOutline), findsOneWidget,
          reason: 'the bypassed heading wears the outline; the live one does '
              'not');
      expect(
        find
            .descendant(
              of: find.byType(EffectParamRowFrb),
              matching: find.byWidgetPredicate(
                  (w) => w is Opacity && w.opacity < 1,
                  description: 'a dimmed row'),
            )
            .evaluate()
            .where((e) => e.findAncestorWidgetOfExactType<FxQuiet>() == null),
        isEmpty,
        reason: 'the 40% dim is gone — the outline carries the state',
      );

      final top = p.layer.getEffects().first;
      await tester.tap(find.byKey(ValueKey<String>('fx-remove-${top.id()}')));
      await tester.pump();
      expect(p.layer.getEffects(), hasLength(1));
    });

    /// Dragging an effect's name onto the lower half of another's card puts it
    /// after that one, the gesture every other list in the application
    /// already uses (docs/07 §6).
    testWidgets('an effect is reordered by dragging its heading',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      p.layer.addEffect(name: 'sharpen');
      await mount(tester, p);

      final before = p.layer.getEffects().map((e) => e.name()).toList();
      expect(before, ['blur', 'sharpen']);

      final from = heading(effectLabelOf('blur'));
      final onto = tester.getRect(find.ancestor(
          of: heading(effectLabelOf('sharpen')),
          matching: find.byType(FxDropZone<String>)));
      final drag = await tester.startGesture(tester.getCenter(from));
      // Past the drag threshold in steps, so the Draggable starts and the
      // target under the pointer is entered before the release.
      await tester.pump(const Duration(milliseconds: 20));
      await drag.moveTo(Offset(onto.center.dx, onto.top + onto.height * 0.75));
      await tester.pump(const Duration(milliseconds: 20));
      await drag.up();
      await tester.pumpAndSettle();

      expect(p.layer.getEffects().map((e) => e.name()).toList(),
          ['sharpen', 'blur']);
    });

    testWidgets('effect and group folds outlive the panel', (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'lens_flare');
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      await tester.ensureVisible(heading('Lens options'));
      await tester.pump();
      await tester.tap(heading('Lens options'));
      await tester.pump();
      expect(find.text('Blades'), findsOneWidget);

      await tester.pumpWidget(const SizedBox());
      await mount(tester, p, transform: false);
      expect(find.text('Blades'), findsOneWidget,
          reason: 'the group came back open');

      final id = p.layer.getEffects().single.id();
      await tester.tap(find.byKey(ValueKey<String>('fx-twirl-$id')));
      await tester.pump();
      await tester.pumpWidget(const SizedBox());
      await mount(tester, p, transform: false);
      expect(heading('Lens options'), findsNothing,
          reason: 'the effect came back shut');
    });

    testWidgets('Reset puts every parameter back and drops its keyframes',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      final before = p.layer.getEffects().single.getValue(id: 'radius');
      await mount(tester, p, transform: false);

      // Animate it and move it away from its default, so Reset has both a
      // changed value and a curve to undo.
      final id = p.layer.getEffects().single.id();
      final stack = p.layer.getEffects();
      stack.single.setValue(
        id: 'radius',
        value: BridgeEffectValue.float(BridgeScalar.keyframed([
          BridgeKeyframe(
            time: const BridgeRational(num: 0, den: 1),
            value: 40,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
        ])),
      );
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await tester.pump();

      await tester.tap(find.byKey(ValueKey<String>('fx-reset-$id')));
      await tester.pump();

      expect(p.layer.getEffects().single.getValue(id: 'radius'), before,
          reason: 'the schema default is written back, curve and all');
    });

    testWidgets(
        'the Transform rows draw every property and commit one at a time',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      expect(heading('Transform'), findsOneWidget);
      for (final row in [
        'Anchor point',
        'Position',
        'Scale',
        'Rotation',
        'Opacity'
      ]) {
        expect(find.text(row), findsOneWidget, reason: row);
      }

      final before = p.layer.getTransform();
      await tester.tap(find.byKey(const ValueKey('tf-opacity')));
      await tester.pump();
      await tester.enterText(find.byType(EditableText).first, '40');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();

      final after = p.layer.getTransform();
      expect((after.opacity as BridgeScalar_Static).field0, 40);
      expect(after.positionX, before.positionX,
          reason: 'one property per op — nothing else moved');
    });

    /// **The stale-value regression.** A row only ever changed when it wrote
    /// the value itself. So an undo moved the picture and left the number
    /// behind, and the same property edited in the Timeline's fold-out never
    /// reached this panel — one miss, two symptoms: nothing here listened to
    /// the engine. Fails without the read model's change subscription and its
    /// revision check.
    testWidgets('an edit made elsewhere, and an undo, both reach the rows',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);
      Finder opacity(String s) => find.descendant(
          of: find.byKey(const ValueKey('tf-opacity')), matching: find.text(s));
      expect(opacity('100%'), findsOneWidget, reason: 'opacity as it starts');

      p.layer.setTransform(
          prop: BridgeTransformProp.opacity, value: BridgeScalar.static_(40));
      await settleFrb(tester,
          until: () => opacity('40%').evaluate().isNotEmpty);
      expect(opacity('40%'), findsOneWidget,
          reason: 'an edit made in the other panel shows here');

      p.state.project!.undo();
      await settleFrb(tester,
          until: () => opacity('100%').evaluate().isNotEmpty);
      expect(opacity('100%'), findsOneWidget,
          reason: 'undo puts the number back, not only the picture');
    });

    /// A camera is 3D by construction whatever its switch says: it
    /// positions in z and looks somewhere, so hiding its z and rotation rows
    /// would gate away the only controls that mean anything on it. The rule
    /// used to live in an engine reader nothing called; now the panel decides
    /// it from the model, and this is what pins that a camera never lost it.
    testWidgets('a camera gets its 3D rows without its switch', (tester) async {
      final p = withLayer();
      final comp = p.uiState.selectedComp!;
      final camera = comp.addCameraLayer();
      p.uiState.selectedLayer.value = camera;
      await mount(tester, p);

      expect(find.text('Rotation x'), findsOneWidget);
      expect(find.text('Rotation y'), findsOneWidget);
      expect(find.byKey(const ValueKey('tf-positionZ')), findsOneWidget);
    });

    /// An animated parameter stays a field (docs/07 §4.3): editing it writes
    /// the key under the playhead — never a static value over the curve,
    /// which would delete every key in one step that looks like nudging a
    /// number.
    testWidgets('editing an animated parameter edits the key, not the curve',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');

      final staged = p.layer.getEffects();
      staged.single.setValue(
        id: 'radius',
        value: BridgeEffectValue.float(BridgeScalar.keyframed([
          BridgeKeyframe(
            time: const BridgeRational(num: 0, den: 1),
            value: 4,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
          BridgeKeyframe(
            time: const BridgeRational(num: 1, den: 1),
            value: 40,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
        ])),
      );
      p.layer.setEffects(effects: staged);

      await mount(tester, p);

      final id = p.layer.getEffects().single.id();
      final field = find.byKey(ValueKey<String>('fx-float-$id-radius'));
      expect(field, findsOneWidget,
          reason: 'an animated parameter keeps its field');

      await tester.drag(field, const Offset(40, 0));
      await tester.pumpAndSettle();

      final after = p.layer.getEffects().single.getValue(id: 'radius');
      final scalar = (after as BridgeEffectValue_Float).field0;
      expect(scalar, isA<BridgeScalar_Keyframed>(),
          reason: 'the curve survives the edit');
      final keys = (scalar as BridgeScalar_Keyframed).field0;
      expect(keys, hasLength(2), reason: 'no key added or lost at a key');
      expect(keys.first.value, greaterThan(4),
          reason: 'the edit landed in the key under the playhead');
      expect(keys.last.value, 40, reason: 'the other key is untouched');
    });
    testWidgets(
        'the lens flare panel folds: point pair, groups, conditional matte rows',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'lens_flare');
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      expect(
        find.byWidgetPredicate((w) {
          final key = w.key;
          return key is ValueKey<String> &&
              key.value.startsWith('fx-row-') &&
              key.value.endsWith('-light_x-pair');
        }),
        findsOneWidget,
      );
      expect(find.text('Light'), findsOneWidget);
      expect(find.text('Light y'), findsNothing);

      expect(heading('Lens options'), findsOneWidget);
      expect(heading('Flare options'), findsOneWidget);
      expect(find.text('Blades'), findsNothing);

      // Threshold is hidden while Source is Manual, and the Matte row shows
      // greyed: it only hides lights there. ("Matte" is this row's label. In
      // Manual the Source dropdown reads "Manual light".)
      expect(find.text('Matte'), findsOneWidget);
      expect(find.text('Threshold'), findsNothing);

      final effects = p.layer.getEffects();
      final fx = effects.single;
      fx.setValue(id: 'source_type', value: const BridgeEffectValue.choice(1));
      p.layer.setEffects(effects: effects);
      p.uiState.model.refresh();
      await tester.pump();
      expect(find.text('Matte'), findsNWidgets(2),
          reason: 'the row label, and the Source dropdown now reading Matte');
      expect(find.text('Threshold'), findsOneWidget);
      expect(find.text('Threshold softness'), findsOneWidget);

      // The Matte's Invert is a row of its own, like every other one, and
      // it greys with the Matte whenever nothing reads the matte.
      final fxId = p.layer.getEffects().single.id();
      final shownRows = find
          .byWidgetPredicate((w) =>
              w.key is ValueKey<String> &&
              (w.key! as ValueKey<String>).value.startsWith('fx-row-$fxId-'))
          .evaluate()
          .map((e) => (
                (e.widget.key! as ValueKey<String>).value,
                tester.getRect(find.byWidget(e.widget)).top,
              ))
          .toList()
        ..sort((a, b) => a.$2.compareTo(b.$2));
      final order = [for (final r in shownRows) r.$1];
      final source = order.indexOf('fx-row-$fxId-source_type');
      expect(order.sublist(source + 1, source + 3),
          ['fx-row-$fxId-matte', 'fx-row-$fxId-matte_invert'],
          reason: 'the Matte and its Invert sit right under Source');

      // The Matte starts pointed at the layer the effect is ON, and the
      // picker says so. Before this it defaulted to None and the effect sat
      // there detecting nothing until you went hunting for another layer —
      // which on an adjustment layer, whose only picture is the composite
      // below, was always the wrong one.
      expect(find.textContaining('(this layer)'), findsOneWidget);

      expect(find.text('Light tint'), findsOneWidget);
      expect(find.text('Use source colour'), findsOneWidget);

      final again = p.layer.getEffects();
      again.single.setValue(
          id: 'source_type', value: const BridgeEffectValue.choice(0));
      p.layer.setEffects(effects: again);
      p.uiState.model.refresh();
      await tester.pump();
      expect(find.text('Light tint'), findsOneWidget);
      expect(find.text('Use source colour'), findsNothing);
      expect(find.text('Matte'), findsOneWidget);
      expect(find.text('Invert'), findsOneWidget,
          reason:
              'the Invert stays beside the Matte, greyed with it in Manual');
    });

    testWidgets('Particulate switches from round particles to sprites',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'particulate');
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      Set<String> shown() => tester
          .widgetList<EffectParamRowFrb>(find.byType(EffectParamRowFrb))
          .map((r) => r.param.id)
          .toSet();

      expect(shown(), isNot(contains('sprite_layer')));
      final staged = p.layer.getEffects();
      staged.single
          .setValue(id: 'particle_shape', value: const BridgeEffectValue.choice(2));
      p.layer.setEffects(effects: staged);
      p.uiState.model.refresh();
      await tester.pump();

      expect(shown(), contains('sprite_layer'));
    });

    testWidgets('a flat Particulate offers a Particles layer', (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'particulate');
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      final id = p.layer.getEffects().single.id();
      final button = find.byKey(ValueKey<String>('fx-particles-layer-$id'));
      expect(button, findsOneWidget);
      await tester.tap(button);
      await tester.pump();

      final made = p.uiState.selectedLayer.value!;
      expect(made.getKind(), BridgeLayerKind.particles);
      await tester.pump();
      expect(find.text('New Particles layer'), findsNothing,
          reason: 'its own particles are in the scene already');
    });

    /// **The uniform Matte row**. Every effect can be driven by a
    /// matte, and the way you say so is the same row everywhere: a layer
    /// picker with an **Invert** beside it, on ONE row. The effect under test
    /// is deliberately an arbitrary one — a plain Gaussian blur, which has no
    /// idea what a matte is — because the point of injecting the pair is that
    /// no effect had to be told.
    testWidgets('every effect gets a Matte row, and binding a layer sticks',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      final other = p.uiState.selectedComp!.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      final id = p.layer.getEffects().single.id();
      // The fold's heading is there at its defaults, shut, where the Timeline
      // and a node box list it too.
      expect(find.byKey(ValueKey<String>('fx-compositing-$id')), findsOneWidget);
      expect(find.byKey(ValueKey<String>('fx-layer-$id-matte')), findsNothing,
          reason: 'shut until it is opened');
      await openCompositing(tester, id);
      final picker = find.byKey(ValueKey<String>('fx-layer-$id-matte'));
      final invert = find.byKey(ValueKey<String>('fx-bool-$id-matte_invert'));
      expect(picker, findsOneWidget,
          reason: 'a blur declares no matte and gets one anyway');
      expect(find.text('Matte'), findsOneWidget);
      expect(find.text('Invert'), findsOneWidget);

      // A row of its own under the picker's, as the Timeline lists it.
      expect(
        find.descendant(
          of: find.byKey(ValueKey<String>('fx-row-$id-matte')),
          matching: invert,
        ),
        findsNothing,
        reason: 'the Invert does not ride beside its picker',
      );
      expect(
        find.descendant(
          of: find.byKey(ValueKey<String>('fx-row-$id-matte_invert')),
          matching: invert,
        ),
        findsOneWidget,
        reason: 'it has a row of its own',
      );

      await tester.tap(invert);
      await tester.pumpAndSettle();
      expect(
        p.layer.getEffects().single.getValue(id: 'matte_invert'),
        isA<BridgeEffectValue_Bool>().having((v) => v.field0, 'invert', isTrue),
        reason: 'ticking Invert reached the document',
      );

      await tester.tap(picker);
      await tester.pumpAndSettle();
      // The entry leads with the layer's number, in a text of its own.
      await tester.tap(find.textContaining(other.getInfo().name).last);
      await tester.pumpAndSettle();
      expect(
        p.layer.getEffects().single.getValue(id: 'matte'),
        isA<BridgeEffectValue_Layer>()
            .having((v) => v.field0, 'matte', other.internallayerId),
        reason: 'the bound matte round-trips through the document',
      );
    });

    /// **The Channel and the Blend are rows of their own**. The engine
    /// injects `matte_channel` beside the matte pair and `blend` beside `mix`;
    /// the panel draws each on a row of its own in the Compositing fold, as
    /// the Timeline does.
    testWidgets('the Channel and the Blend are rows of their own',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      final id = p.layer.getEffects().single.id();
      await openCompositing(tester, id);
      final channel =
          find.byKey(ValueKey<String>('fx-choice-$id-matte_channel'));
      final blend = find.byKey(ValueKey<String>('fx-choice-$id-blend'));
      expect(
        find.descendant(
            of: find.byKey(ValueKey<String>('fx-row-$id-matte_channel')),
            matching: channel),
        findsOneWidget,
        reason: 'the Channel choice has a row of its own',
      );
      expect(
        find.descendant(
            of: find.byKey(ValueKey<String>('fx-row-$id-blend')),
            matching: blend),
        findsOneWidget,
        reason: 'the Blend choice has a row of its own',
      );
      expect(
        find.descendant(
            of: find.byKey(ValueKey<String>('fx-row-$id-mix')),
            matching: blend),
        findsNothing,
      );

      await tester.tap(blend);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Add').last);
      await tester.pumpAndSettle();
      expect(
        p.layer.getEffects().single.getValue(id: 'blend'),
        isA<BridgeEffectValue_Choice>()
            .having((v) => v.field0, 'blend', isNot(0)),
        reason: 'picking a blend mode reached the document',
      );
    });

    /// **P0 — copying an effect and pasting it did nothing** (owner, desk
    /// test). The chord had no handler on this panel at all, so it went to the
    /// shell, where `copySelectionFrb` offers it first to whichever panel has
    /// *claimed* copy for keyframes — and a paste that answers the claim puts
    /// keys back, not the effect. The panel now claims both chords while it is
    /// the active one, chaining onto whatever held them, which is what makes
    /// the round trip land.
    testWidgets('Copy and Paste carry an effect, onto another layer too',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      p.layer.addEffect(name: 'vignette');

      // Anything at all could have claimed the chord already — this is exactly
      // what the Timeline does with a property row picked — and the effect
      // must still win while this panel is the one being used. Set before the
      // panel mounts, because chaining is what mounting does.
      p.uiState.copyClaim = () => true;
      p.uiState.pasteClaim = () => true;

      await mount(tester, p);
      p.uiState.activePane.value = Panel.effectControls.pane();

      final second = p.layer.getEffects()[1];
      await tester.tap(heading(effectLabelOf(second.name())));
      await tester.pumpAndSettle();
      expect(p.uiState.selectedEffects.value, [second.id()]);

      expect(copySelectionFrb(p.uiState), isTrue);
      expect(p.uiState.clipboard.kind, ClipboardKind.effects,
          reason: 'the picked effect went on the clipboard, not the keys a '
              'panel elsewhere had claimed');

      final other = p.uiState.selectedComp!.addSolidLayer();
      p.uiState.setSelection([other]);
      await tester.pumpAndSettle();

      Future<void> paste() async {
        await pasteSelectionFrb(
            p.state, p.uiState, p.uiState.selectedComp, other);
        await tester.pumpAndSettle();
      }

      await paste();
      expect(other.getEffects(), hasLength(1),
          reason: 'one effect, not the whole stack it was picked out of');
      expect(other.getEffects().single.name(), second.name());
      expect(other.getEffects().single.id(), isNot(second.id()),
          reason: 'a pasted effect is a fresh instance, never a shared id');

      expect(heading(effectLabelOf(second.name())), findsOneWidget);

      await paste();
      expect(other.getEffects(), hasLength(2));
    });

    testWidgets('Remove expression keeps the number its own row showed',
        (tester) async {
      final p = withLayer();
      for (var i = 0; i < 2; i++) {
        p.layer.addEffect(name: 'blur');
      }
      const param = 'radius';
      void write(int at, BridgeScalar value) {
        final stack = p.layer.getEffects();
        stack[at].setValue(id: param, value: BridgeEffectValue.float(value));
        p.layer.setEffects(effects: stack);
      }

      for (final (at, own) in [5.0, 30.0].indexed) {
        write(at, BridgeScalar.static_(own));
        write(
            at,
            const BridgeScalar.expression(
                'value + 10', BridgeExpressionLanguage.javaScript));
      }
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);
      final second = p.layer.getEffects()[1];
      final row = find.byWidgetPredicate((w) =>
          w is EffectParamRowFrb &&
          w.effectId == second.id() &&
          w.param.id == param);
      await tester.ensureVisible(row);
      await tester.tapAt(tester.getTopLeft(row) + const Offset(60, 8),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('param-menu-no-expression')));
      await tester.pumpAndSettle();
      expect(
          p.layer.getEffects()[1].getValue(id: param),
          const BridgeEffectValue.float(BridgeScalar.static_(40)));
    });

    testWidgets("Reset on a group's heading centres its point again",
        (tester) async {
      final p = withLayer();
      final comp = p.uiState.selectedComp!;
      final was = comp.getSettings();
      comp.setSettings(
          settings: BridgeCompSettings(
        name: was.name,
        width: 640,
        height: 360,
        fpsNum: was.fpsNum,
        fpsDen: was.fpsDen,
        duration: was.duration,
        background: was.background,
        shutterAngle: was.shutterAngle,
        motionBlurSamples: was.motionBlurSamples,
        motionBlurLimit: was.motionBlurLimit,
      ));
      comp.addSolidLayer();
      final layer = comp.getLayers().first;
      p.uiState.selectedLayer.value = layer;
      layer.addEffect(name: 'sprite_flare');
      final start = layer.getEffects().single.getValue(id: 'centre_x');
      final stack = layer.getEffects();
      stack.single.setValue(
          id: 'centre_x',
          value: const BridgeEffectValue.float(BridgeScalar.static_(12)));
      layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);
      await tester.tapAt(tester.getCenter(find.text('Centre').first),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Reset'));
      await tester.pumpAndSettle();
      expect(layer.getEffects().single.getValue(id: 'centre_x'), start);
    });

    testWidgets("a shut heading holds its colour's keys", (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'fill');
      BridgeScalar keyed() => BridgeScalar.keyframed([
            for (final (at, value) in [0.0, 1.0].indexed)
              BridgeKeyframe(
                time: BridgeRational(num: at, den: 1),
                value: value,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              ),
          ]);
      final stack = p.layer.getEffects();
      stack.single.setValue(
          id: 'colour',
          value: BridgeEffectValue.colour(BridgeColour(
              r: keyed(), g: keyed(), b: keyed(), a: keyed())));
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);
      expect(
          tester
              .widgetList<FxSection>(find.byType(FxSection))
              .expand((s) => s.summaryKeys),
          isNotEmpty);
    });

    /// **Rename is on the heading's menu** (owner, desk test). `Enter` on the
    /// selected effect was the only way in, and a keyboard-only act is one
    /// nobody finds. It is the menu rather than a double-click on the name
    /// because that is the pattern the application already settled on:
    /// renaming came off a list row's second click and went on the row menu
    /// instead. An effect heading is a list row.
    testWidgets('the heading menu renames the effect, in one undo step',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      await mount(tester, p);

      final effect = p.layer.getEffects().single;
      Future<void> openMenu() async {
        await tester.tapAt(
          tester.getCenter(heading(effectLabelOf(effect.name()))),
          buttons: kSecondaryButton,
        );
        await tester.pumpAndSettle();
      }

      await openMenu();
      await tester
          .tap(find.byKey(ValueKey<String>('fx-menu-rename-${effect.id()}')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('fx-rename-field')), findsOneWidget,
          reason: 'the menu opened the heading\'s own inline editor');

      await tester.enterText(
          find.byKey(const ValueKey('fx-rename-field')), 'Soften the sign');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();

      expect(heading('Soften the sign'), findsOneWidget);
      expect(
          p.layer.getEffects().single.getInfo().customName, 'Soften the sign');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(p.layer.getEffects().single.getInfo().customName, isNull,
          reason: 'one rename, one undo step');

      await openMenu();
      await tester
          .tap(find.byKey(ValueKey<String>('fx-menu-rename-${effect.id()}')));
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(const ValueKey('fx-rename-field')), '');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(p.layer.getEffects().single.getInfo().customName, isNull);
      expect(heading(effectLabelOf('blur')), findsOneWidget);
    });

    testWidgets('a mask-path row lists this layer’s masks, First mask first',
        (tester) async {
      final p = withLayer();
      BridgeMask maskNamed(String name, double x) => BridgeMask(
            id: UuidValue.fromString(const Uuid().v4()),
            name: name,
            vertices: [
              BridgeVertex(
                  x: x, y: 0, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
              BridgeVertex(
                  x: x + 10,
                  y: 0,
                  tanInX: 0,
                  tanInY: 0,
                  tanOutX: 0,
                  tanOutY: 0),
              BridgeVertex(
                  x: x + 10,
                  y: 8,
                  tanInX: 0,
                  tanInY: 0,
                  tanOutX: 0,
                  tanOutY: 0),
            ],
            closed: true,
            inverted: false,
            opacity: const BridgeScalar.static_(100),
            mode: BridgeMaskMode.add,
            feather: const BridgeScalar.static_(0),
            vertexFeather: const [],
            expansion: const BridgeScalar.static_(0),
            pathKeys: const [],
          );
      p.layer.addMask(mask: maskNamed('Outline', 0));
      p.layer.addMask(mask: maskNamed('Highlight', 40));
      p.uiState.model.refresh();

      p.layer.addEffect(name: 'blur');
      final fx = p.layer.getEffects().single;
      final id = fx.id();
      BridgeEffectValue? written;
      const param = BridgeParamInfo(
        id: 'path',
        label: 'Path',
        kind: BridgeParamKind.maskPath(unset: BridgeUnsetMask.firstMask),
        unit: BridgeUnit.raw,
        derived: false,
      );

      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: EffectParamRowFrb(
          effectId: id,
          param: param,
          value: const BridgeEffectValue.maskPath(),
          comp: p.uiState.selectedComp!,
          playheadFrame: 0,
          onSeek: (_) {},
          onWrite: (_, __, v) => written = v,
          onLive: (_, __, ___) {},
          ownerLayerId: p.layer.internallayerId,
          ownerLayers: p.uiState.model.layers,
        ),
      ));
      await tester.pumpAndSettle();

      final picker = find.byKey(ValueKey<String>('fx-mask-$id-path'));
      expect(picker, findsOneWidget);
      expect(find.text('First mask'), findsOneWidget,
          reason: 'an unset row means the layer’s first mask, not "None"');

      await tester.tap(picker);
      await tester.pumpAndSettle();
      expect(find.text('Outline'), findsOneWidget);
      expect(find.text('Highlight'), findsOneWidget);

      await tester.tap(find.text('Highlight').last);
      await tester.pumpAndSettle();
      expect(
        written,
        isA<BridgeEffectValue_MaskPath>().having(
          (v) => v.field0,
          'mask',
          p.layer.getMasks()[1].id,
        ),
        reason: 'picking a mask writes that mask, as a MaskPath value',
      );
    });

    ({
      LumitState state,
      LumitUiState uiState,
      LayerReference layer,
      UuidValue effect,
    }) withClips() {
      final p = withLayer();
      final comp = p.uiState.selectedComp!;
      p.layer.cutClipAt(frame: 40);
      final other = p.state.project!.importFootage(path: 'C:/clips/other.mov');
      comp.addFootageLayer(footage: other);
      p.uiState.model.refresh();
      p.layer.addEffect(name: 'blur');
      return (
        state: p.state,
        uiState: p.uiState,
        layer: p.layer,
        effect: p.layer.getEffects().single.id(),
      );
    }

    Widget clipRow(
      ({
        LumitState state,
        LumitUiState uiState,
        LayerReference layer,
        UuidValue effect,
      }) p,
      Map<String, BridgeEffectValue> siblings,
      void Function(BridgeEffectValue) onWrite,
    ) =>
        hostPanel(
          state: p.state,
          uiState: p.uiState,
          child: EffectParamRowFrb(
            effectId: p.effect,
            param: const BridgeParamInfo(
              id: 'clip',
              label: 'Clip',
              kind: BridgeParamKind.clip(),
              unit: BridgeUnit.raw,
              derived: false,
            ),
            value: const BridgeEffectValue.clip(),
            comp: p.uiState.selectedComp!,
            playheadFrame: 0,
            onSeek: (_) {},
            onWrite: (_, __, v) => onWrite(v),
            onLive: (_, __, ___) {},
            ownerLayerId: p.layer.internallayerId,
            ownerLayers: p.uiState.model.layers,
            siblings: siblings,
          ),
        );

    /// **A clip picker offers the clips of the layer its own Layer row names,
    /// and nobody else's** (docs/impl/audio-nodes.md §3, plan 4).
    ///
    /// A clip belongs to a layer, so a row cannot reach across and name a clip
    /// on another one. Two cuts of the same file are two entries, because an
    /// entry is what it plays *and* where it starts.
    testWidgets('a clip row lists only the named layer\'s clips',
        (tester) async {
      final p = withClips();
      BridgeEffectValue? written;
      await tester.pumpWidget(clipRow(
        p,
        {'audio': BridgeEffectValue.layer(p.layer.internallayerId)},
        (v) => written = v,
      ));
      await tester.pumpAndSettle();

      await tester
          .tap(find.byKey(ValueKey<String>('fx-clip-${p.effect}-clip')));
      await tester.pumpAndSettle();
      expect(find.text('shot.mov · 0'), findsOneWidget);
      expect(find.text('shot.mov · 40'), findsOneWidget);
      expect(find.textContaining('other.mov'), findsNothing,
          reason: 'a clip on another layer is not this row\'s to name');

      await tester.tap(find.text('shot.mov · 40').last);
      await tester.pumpAndSettle();
      final clips = p.layer.getClips()
        ..sort((a, b) => a.startFrame.compareTo(b.startFrame));
      expect(
        written,
        isA<BridgeEffectValue_Clip>()
            .having((v) => v.field0, 'clip', clips[1].id),
        reason: 'picking a clip writes that clip, as a Clip value',
      );
    });

    /// **Lifting a number off the picture must not throw the curve away.**
    ///
    /// The colour swatch already had this right: a picked channel goes
    /// through `scalarWithValueAt`, so a keyed colour takes a key at the
    /// playhead. The two *number* pickers beside it did not — the focal-point
    /// dropper and the x/y crosshair both stated a bare static — so picking a
    /// focus distance on an animated depth-of-field deleted every keyframe it
    /// had, which is the opposite of the gesture's whole meaning.
    ///
    /// Typing the same number keeps the curve, so picking it must too.
    testWidgets('picking a focus distance keys it rather than flattening it',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      final id = p.layer.getEffects().single.id();

      // Two keys, neither of them under the playhead: a pick at frame 0 has to
      // leave both standing and plant a third.
      BridgeKeyframe key(int frame, double value) => BridgeKeyframe(
            time: p.uiState.selectedComp!.timeOfFrame(frame: frame),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      final animated = BridgeScalar.keyframed([key(10, 0.2), key(20, 0.8)]);

      BridgeEffectValue? written;
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: EffectParamRowFrb(
          effectId: id,
          // The focal point of a depth-of-field: the one row that offers a
          // depth dropper, and it offers it only beside a `depth` layer.
          param: const BridgeParamInfo(
            id: 'focus',
            label: 'Focus',
            kind: BridgeParamKind.float(
                default_: 0.5,
                sliderMin: 0,
                sliderMax: 1,
                hardMin: 0,
                hardMax: 1),
            unit: BridgeUnit.raw,
            derived: false,
          ),
          value: BridgeEffectValue.float(animated),
          siblings: {
            'depth': BridgeEffectValue.layer(p.layer.internallayerId),
          },
          comp: p.uiState.selectedComp!,
          playheadFrame: 0,
          onSeek: (_) {},
          onWrite: (_, __, v) => written = v,
          onLive: (_, __, ___) {},
          ownerLayerId: p.layer.internallayerId,
          ownerLayers: p.uiState.model.layers,
        ),
      ));
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(ValueKey<String>('dropper-fx-$id-focus')));
      await tester.pumpAndSettle();
      final arm = p.uiState.dropper.value;
      expect(arm, isNotNull, reason: 'the tap armed the dropper');
      arm!.onPick(const DropperSample(
          r: 0, g: 0, b: 0, depth: 0.4, x: 4, y: 4, region: 1));
      await tester.pumpAndSettle();

      final value = written;
      expect(value, isA<BridgeEffectValue_Float>());
      final scalar = (value as BridgeEffectValue_Float).field0;
      expect(scalar, isA<BridgeScalar_Keyframed>(),
          reason: 'a pick on a keyed property stays keyed — it is a typed '
              'value, not a reset');
      final keys = (scalar as BridgeScalar_Keyframed).field0;
      expect(keys.length, 3,
          reason: 'the two keys that were there survive, and the pick plants '
              'a third under the playhead');
      expect(keys.first.value, closeTo(0.4, 1e-9),
          reason: 'the new key at frame 0 carries the sampled depth');
      expect([keys[1].value, keys[2].value], [0.2, 0.8],
          reason: 'the keys away from the playhead are untouched');

      p.uiState.playheadFrame.value = 30;
      await tester.pumpAndSettle();
      p.uiState.dropper.value!.onPick(const DropperSample(
          r: 0, g: 0, b: 0, depth: 0.6, x: 4, y: 4, region: 1));
      final later = ((written as BridgeEffectValue_Float).field0
              as BridgeScalar_Keyframed)
          .field0;
      expect(later.map((k) => k.value), [0.2, 0.8, closeTo(0.6, 1e-9)]);
      p.uiState.setSelectedComp(p.state.project!.newComposition(name: 'B'));
      expect(p.uiState.dropper.value, isNull);
    });

    /// A point is two wells with a chain between them, and the chain is a real
    /// undoable edit on the instance — not a Dart-side flag.
    testWidgets('a point pair chains and unchains, undoably', (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'lens_flare');
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      final id = p.layer.getEffects().single.id();
      final chain = find.byKey(ValueKey<String>('fx-pair-link-$id-light_x'));
      expect(chain, findsOneWidget, reason: 'the pair draws a chain');
      expect(p.layer.getInfo().effects.single.linkedPairs, isEmpty,
          reason: 'a pair starts separate, which is every older project');

      await tester.tap(chain);
      await tester.pumpAndSettle();
      expect(p.layer.getInfo().effects.single.linkedPairs, ['light']);

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(p.layer.getInfo().effects.single.linkedPairs, isEmpty);
    });

    /// A **keyed** other half of a static well scales whole: every key's
    /// value times the factor, every key's time, interpolation and eased
    /// shape held. Scaling only the number under the playhead would plant
    /// keys nobody made.
    testWidgets('a chained pair scales a keyed half key by key',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'lens_flare');
      p.uiState.model.refresh();
      await mount(tester, p, transform: false);

      final id = p.layer.getEffects().single.id();
      BridgeScalar scalarOf(String param) => (p.layer
              .getInfo()
              .effects
              .single
              .values
              .firstWhere((e) => e.id == param)
              .value as BridgeEffectValue_Float)
          .field0;

      const eased =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 12, influence: 0.4));
      final keys = [
        const BridgeKeyframe(
          time: BridgeRational(num: 0, den: 1),
          value: 50,
          interpIn: BridgeSideInterp.linear(),
          interpOut: eased,
        ),
        const BridgeKeyframe(
          time: BridgeRational(num: 1, den: 1),
          value: -20,
          interpIn: eased,
          interpOut: BridgeSideInterp.hold(),
        ),
      ];
      final stack = p.layer.getEffects();
      stack.single
        ..setValue(
            id: 'light_x',
            value: const BridgeEffectValue.float(BridgeScalar.static_(100)))
        ..setValue(
            id: 'light_y',
            value: BridgeEffectValue.float(BridgeScalar.keyframed(keys)));
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();

      Future<void> typeX(String value) async {
        await tester.tap(find.byKey(ValueKey<String>('fx-float-$id-light_x')));
        await tester.pump();
        await tester.enterText(find.byType(EditableText).first, value);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pumpAndSettle();
      }

      await typeX('200');
      expect(scalarOf('light_y'), BridgeScalar.keyframed(keys),
          reason: 'a separate pair moves alone, curve and all');

      await tester
          .tap(find.byKey(ValueKey<String>('fx-pair-link-$id-light_x')));
      await tester.pumpAndSettle();
      await typeX('400');

      final scaled = scalarOf('light_y') as BridgeScalar_Keyframed;
      expect(scaled.field0.length, 2, reason: 'no key is added or dropped');
      expect([for (final k in scaled.field0) k.value], [100.0, -40.0],
          reason: 'x doubled, so every key doubled');
      expect(
          [for (final k in scaled.field0) k.time], [keys[0].time, keys[1].time],
          reason: 'times are the other axis');
      expect(scaled.field0.first.interpIn, const BridgeSideInterp.linear());
      expect(scaled.field0.last.interpOut, const BridgeSideInterp.hold());
      expect(
          scaled.field0.first.interpOut,
          const BridgeSideInterp.bezier(
              BridgeBezierSide(speed: 24, influence: 0.4)),
          reason: 'speed lives on the value axis and scales with it; '
              'influence is the shape and does not');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(scalarOf('light_y'), BridgeScalar.keyframed(keys));
      expect(scalarOf('light_x'), const BridgeScalar.static_(200),
          reason: 'the pair is one op, so one undo puts both back');

      // Nought has no factor: a pair dragged off zero separates rather than
      // multiplying a whole curve by nothing.
      final zeroed = p.layer.getEffects();
      zeroed.single.setValue(
          id: 'light_x',
          value: const BridgeEffectValue.float(BridgeScalar.static_(0)));
      p.layer.setEffects(effects: zeroed);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      await typeX('50');
      expect(scalarOf('light_y'), BridgeScalar.keyframed(keys),
          reason: 'every number is nought times something');
    });

    /// **A driven parameter says so in the stopwatch's column**: a driver
    /// wired to it wins over its keyframes, so the hollow ring and the word
    /// *driven* stand where the stopwatch and the key navigator were — neither
    /// means anything on a row with no keys of its own — and the value field
    /// keeps drawing the number while refusing every gesture on it.
    testWidgets('a driven parameter marks the left of the row and goes deaf',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'blur');
      final effect = p.layer.getEffects().single.id();
      final made = p.layer.newDriver(name: 'wiggle');
      p.layer.setGraph(
        drivers: [made],
        wiring: BridgeGraphWiring(
          edges: [
            BridgeGraphEdge(
              from: BridgeOutputRef.driver(node: made.id(), port: 'value'),
              to: BridgeInputRef.param(
                  node: BridgeNodeRef.effect(effect), port: 'radius'),
            ),
          ],
          layout: const [],
          exposed: const [],
          groups: const [],
          outUnwired: false,
        ),
      );
      await mount(tester, p);

      final mark = find.byKey(ValueKey<String>('fx-driven-$effect-radius'));
      final field = find.byKey(ValueKey<String>('fx-float-$effect-radius'));
      expect(mark, findsOneWidget);
      expect(find.text('driven'), findsOneWidget);
      expect(find.byKey(ValueKey<String>('kf-stopwatch-$effect-radius')),
          findsNothing,
          reason: 'a driven row has no keys of its own to switch on');
      expect(find.byKey(ValueKey<String>('kf-toggle-$effect-radius')),
          findsNothing,
          reason: 'nor any to step between');
      expect(tester.getTopLeft(mark).dx, lessThan(tester.getTopLeft(field).dx),
          reason: 'the mark takes the column the stopwatch had, on the left');
      expect(field, findsOneWidget,
          reason: 'the number the row holds is still worth reading');
      expect(find.ancestor(of: field, matching: find.byType(IgnorePointer)),
          findsWidgets,
          reason: 'but the wire decides the value, so the field takes no '
              'gesture');

      // Unwire it and the ordinary control comes straight back. The staged
      // instance above was consumed by its own commit, so this reads a fresh
      // one — the same rule every staged handle on this seam follows.
      p.layer.setGraph(
        drivers: p.layer.getGraphDrivers(),
        wiring: const BridgeGraphWiring(
            outUnwired: false, edges: [], layout: [], exposed: [], groups: []),
      );
      p.uiState.model.refresh();
      await tester.pump();
      expect(find.byKey(ValueKey<String>('fx-driven-$effect-radius')),
          findsNothing);
    });

    testWidgets("a clip's card shows its wires and opens its shader's graph",
        (tester) async {
      final p = withLayer();
      final id = p.layer.getClips().single.id;
      p.layer.addClipEffect(clip: id, name: 'blur');
      p.layer.addClipEffect(clip: id, name: 'custom_shader');
      final worn = p.layer.forGraph(id);
      final [blur, shader] = [
        for (final e in p.layer.getClipEffects(clip: id, onCompClock: true))
          e.id()
      ];
      final made = worn.newDriver(name: 'wiggle');
      worn.setGraph(
        drivers: [made],
        wiring: BridgeGraphWiring(
          edges: [
            BridgeGraphEdge(
              from: BridgeOutputRef.driver(node: made.id(), port: 'value'),
              to: BridgeInputRef.param(
                  node: BridgeNodeRef.effect(blur), port: 'radius'),
            ),
          ],
          layout: const [],
          exposed: const [],
          groups: const [],
          outUnwired: false,
        ),
      );
      await mount(tester, p);
      p.uiState.selectTimelineClip(p.layer, id);
      await tester.pump();

      expect(find.byKey(ValueKey<String>('fx-driven-$blur-radius')),
          findsOneWidget);
      final open = find.byKey(ValueKey<String>('fx-open-graph-$shader'));
      await tester.ensureVisible(open);
      await tester.tap(open);
      final entry = p.uiState.shaderGraphEntry.value!;
      expect((entry.effect, entry.layer), (shader, worn));

      final clip = clipFoldPrefix(id);
      p.uiState.folds.timelineOpen.addAll([clip, effectPath(clip, '$blur')]);
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpWidget(hostPanel(
          state: p.state,
          uiState: p.uiState,
          child: const CutTimelinePanelFrb()));
      await tester.pumpAndSettle();
      expect(find.byKey(ValueKey<String>('fx-driven-$blur-radius')),
          findsOneWidget);
    });

    // -------------------------------------------------------------------
    // A command on a picked run acts on the whole run.
    //
    // `_withHandle` matched one effect id and returned after the first hit, so
    // the enable switch, the × and the menu's Remove and Move commands were
    // all singular while Copy - two rows away in the same menu - already took
    // the picked run. They ask the same question now: `effectsToCopy`.
    // -------------------------------------------------------------------

    /// **Where a picked run lands when it is moved**. Each effect is
    /// taken out and put back at the target index, so the run has to be walked
    /// from the far end - otherwise it arrives inside out.
    testWidgets('Move to top takes the picked run, in its own order',
        (tester) async {
      final p = withLayer();
      for (final name in ['blur', 'vignette', 'invert', 'tint']) {
        p.layer.addEffect(name: name);
      }
      await mount(tester, p, transform: false);
      final stack = p.layer.getEffects();
      p.uiState.setEffectSelection(p.layer, [stack[2].id(), stack[3].id()]);
      await tester.pump();

      final list = tester.stateList<ScrollableState>(find.byType(Scrollable))
          .firstWhere((s) => s.position.axis == Axis.vertical);
      list.position.jumpTo(list.position.maxScrollExtent);
      await tester.pumpAndSettle();
      await tester.tapAt(
        tester.getCenter(heading(effectLabelOf(stack[2].name()))),
        buttons: kSecondaryButton,
      );
      await tester.pumpAndSettle();
      await tester
          .tap(find.byKey(ValueKey<String>('fx-menu-move-${stack[2].id()}')));
      await tester.pumpAndSettle();
      await tester
          .tap(find.byKey(ValueKey<String>('fx-menu-top-${stack[2].id()}')));
      await tester.pumpAndSettle();

      expect([
        for (final e in p.layer.getEffects()) e.name()
      ], [
        stack[2].name(),
        stack[3].name(),
        stack[0].name(),
        stack[1].name(),
      ]);
    });

    testWidgets('Move up and Move down carry the whole picked run one place',
        (tester) async {
      final p = withLayer();
      for (final name in ['blur', 'vignette', 'invert', 'tint']) {
        p.layer.addEffect(name: name);
      }
      await mount(tester, p, transform: false);
      final stack = p.layer.getEffects();
      p.uiState.setEffectSelection(p.layer, [stack[1].id(), stack[2].id()]);
      await tester.pump();

      Future<List<String>> move(int from, String way) async {
        await tester.tapAt(
          tester.getCenter(heading(effectLabelOf(stack[from].name()))),
          buttons: kSecondaryButton,
        );
        await tester.pumpAndSettle();
        final id = stack[from].id();
        await tester.tap(find.byKey(ValueKey<String>('fx-menu-move-$id')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(ValueKey<String>('fx-menu-$way-$id')));
        await tester.pumpAndSettle();
        return [for (final e in p.layer.getEffects()) e.name()];
      }

      expect(await move(2, 'up'), ['vignette', 'invert', 'blur', 'tint']);
      expect(await move(1, 'down'), ['blur', 'vignette', 'invert', 'tint']);
      expect(await move(1, 'down'), ['blur', 'tint', 'vignette', 'invert']);
    });

    /// **Delete removes the picked effects** (item 6.6) — claimed rather than
    /// handled on the keyboard, because the shell's own Delete removes the
    /// *layer* and every hardware-keyboard handler runs on every key. The
    /// shell asks the claim first; this is that call.
    testWidgets('Delete removes the picked effects, and nothing else',
        (tester) async {
      final p = withLayer();
      for (final name in ['blur', 'vignette', 'invert']) {
        p.layer.addEffect(name: name);
      }
      await mount(tester, p, transform: false);
      final stack = p.layer.getEffects();
      p.uiState.activePane.value = Panel.effectControls.pane();

      expect(p.uiState.deleteClaim, isNotNull,
          reason: 'the panel claims Delete while it is mounted');
      expect(p.uiState.deleteClaim!(), isFalse,
          reason: 'nothing picked is not this panel’s Delete — the layer '
              'selection is what the shell falls back to');

      p.uiState.setEffectSelection(p.layer, [stack[0].id(), stack[2].id()]);
      await tester.pump();
      expect(p.uiState.deleteClaim!(), isTrue);
      await tester.pump();

      expect(
          [for (final e in p.layer.getEffects()) e.name()], [stack[1].name()],
          reason: 'the picked run went and the unpicked effect stayed');
      expect(p.uiState.selectedEffects.value, isEmpty,
          reason: 'nothing is picked once it no longer exists');
      expect(p.layer.getInfo().name, isNotEmpty,
          reason: 'the layer itself is untouched');
      p.state.project!.undo();
      expect(p.layer.getEffects().length, 3,
          reason: 'one undo brings the whole run back');
    });

    testWidgets('Select all leaves the layer alone while a clip is on show',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      final layer = comp.addSequenceLayer()
        ..addClip(footage: footage, atFrame: 0, overlap: false)
        ..addEffect(name: 'blur');
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer
        ..activePane.value = Panel.effectControls.pane()
        ..selectTimelineClip(layer, layer.getClips().single.id);
      await mount(tester, (state: p.state, uiState: p.uiState, layer: layer));

      p.uiState.selectAllRequest.value++;
      expect(p.uiState.selectedEffects.value, isEmpty);

      p.uiState.clearTimelineClips();
      await tester.pumpAndSettle();
      p.uiState.selectAllRequest.value++;
      expect(p.uiState.selectedEffects.value, hasLength(1));
    });

    /// **A Custom shader's rows are the ones its own source declares**
    /// (docs/impl/custom-shader.md §1.5, CS2). Every other effect's controls are
    /// the same on every layer they are dropped on; this one's come from the
    /// shader *this copy of it* holds, and they have to be ordinary rows once
    /// they get here — same widgets, same labels, same everything.
    testWidgets("a Custom shader's rows come from the shader it holds",
        (tester) async {
      const twoRows = r"""
struct Params {
    /// @slider(0, 200) @default(25) @unit(px) Ripple radius
    radius: f32,
    /// @colour @default(1, 0.5, 0.2, 1) Ripple tint
    tint: vec4<f32>,
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    return lumit_sample(uv) * p.tint * p.radius;
}
""";

      final p = withLayer();
      p.layer.addEffect(name: 'custom_shader');
      await mount(tester, p, transform: false);

      // A fresh instance draws its declared rows and nothing else: an effect
      // the user has not filled in yet is a passthrough, not a failure.
      expect(heading('Custom shader'), findsOneWidget);
      expect(find.text('Edit shader…'), findsOneWidget,
          reason: 'the two Action rows are declared, so they draw');
      expect(find.text('Load from file…'), findsOneWidget);
      expect(find.text('Ripple radius'), findsNothing);

      final stack = p.layer.getEffects();
      stack.single.setShaderSource(source: twoRows, origin: null);
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();

      expect(find.text('Ripple radius'), findsOneWidget,
          reason: "the source's own uniforms are rows in the panel");
      expect(find.text('Ripple tint'), findsOneWidget);

      // A shader that will not compile wears the calm badge, with the
      // compiler's own sentence beneath it and its line numbers moved onto the
      // text the user typed — and the rows below it stay live.
      final broken = p.layer.getEffects();
      broken.single.setShaderSource(
        source: 'fn shade(uv: vec2<f32>) -> vec4<f32> {\n'
            '    let a = 1.0;\n'
            '    return nonesuch(uv);\n}\n',
        origin: null,
      );
      p.layer.setEffects(effects: broken);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();

      expect(find.textContaining('wgsl:3:'), findsOneWidget,
          reason: 'the compiler names line 3 of the three lines they wrote');
    });

    testWidgets('an OCIO name row lists the config and writes the name',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'ocio_colour_space');
      p.uiState.colourSummary = const BridgeColourSummary(
        path: 'config.ocio',
        loaded: true,
        problem: '',
        problemArgs: [],
        problemEnglish: '',
        spaces: ['lin', 'srgb_texture'],
        displays: [],
        looks: [],
        name: 'test config',
        workingFromConfig: false,
        workingSpace: '',
        problems: [],
      );
      await mount(tester, p, transform: false);

      final id = p.layer.getEffects().single.id();
      final row = find
          .byKey(ValueKey<String>('fx-colour-name-$id-output_colour_space'));
      expect(row, findsOneWidget);
      await tester.tap(row);
      await tester.pumpAndSettle();
      await tester.tap(find.text('srgb_texture').last);
      await tester.pumpAndSettle();

      expect(
        p.layer.getEffects().single.getValue(id: 'output_colour_space'),
        isA<BridgeEffectValue_Text>()
            .having((v) => v.field0, 'name', 'srgb_texture'),
        reason: 'the pick reached the document as the config spells it',
      );
    });

    testWidgets('a text row commits what is typed, in one undo step',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'label_points');
      await mount(tester, p, transform: false);

      final id = p.layer.getEffects().single.id();
      String text() => (p.layer.getEffects().single.getValue(id: 'text')
              as BridgeEffectValue_Text)
          .field0;
      final row = find.byKey(ValueKey<String>('fx-text-$id-text'));
      expect(row, findsOneWidget);
      expect(text(), isEmpty);

      await tester.enterText(row, '{index}: {x}');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(text(), '{index}: {x}',
          reason: 'the typed text reached the document');

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(text(), isEmpty, reason: 'one commit, one undo step');
    });

    /// **The Node graph card's Open graph row** (docs/impl/node-graph-comp.md
    /// §4.4): it fronts the composition the effect applies, the way the Custom
    /// shader's Edit enters its inner graph. Fronting a comp is not an event
    /// the engine could answer, so the panel takes this row itself.
    testWidgets('a Node graph effect opens the graph it applies',
        (tester) async {
      final p = withLayer();
      final graph = p.state.project!.newNodeGraph(name: 'Wires');
      p.layer.addNodeGraphEffect(graph: graph);
      p.uiState.model.refresh();
      await mount(tester, p);

      final id = p.layer.getEffects().single.id();
      await tester.tap(find.byKey(ValueKey<String>('fx-action-$id-open')));
      await tester.pumpAndSettle();

      expect(p.uiState.selectedComp?.internalid, p.layer.internalcompId);
      expect(p.uiState.nodeSubject?.internalid, graph.internalid);
      p.uiState.leaveClipGraph();
      expect(p.uiState.nodeSubject?.internalid, p.layer.internalcompId);
    });

  }, skip: !engineAvailable);

  // The logarithmic slider's own arithmetic, which needs no engine: a
  // frequency row spends half its travel in the bottom decade or the control
  // is useless (docs/impl/audio-effects.md §2).
  group('Logarithmic slider travel', () {
    test('travel and value are inverses of one another', () {
      for (final hz in [20.0, 100.0, 1000.0, 4400.0, 20000.0]) {
        final t = logSliderTravel(hz, 20, 20000);
        expect(logSliderValue(t, 20, 20000), closeTo(hz, 1e-6),
            reason: 'the thumb comes back to \$hz');
      }
    });

    test('a range through zero falls back to linear rather than a NaN', () {
      expect(logSliderUsable(0, 100), isFalse);
      expect(logSliderValue(0.5, 0, 100), closeTo(50, 1e-9));
      expect(logSliderTravel(50, 0, 100), closeTo(0.5, 1e-9));
      expect(logSliderValue(0.25, -1, 1), closeTo(-0.5, 1e-9));
    });
  });
}
