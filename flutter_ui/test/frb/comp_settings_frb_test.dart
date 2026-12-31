// The Composition settings / New composition dialogue.
//
// Two things are worth testing here and both were bugs before it: what the
// dialogue *writes* when only the frame rate changes, and how the two text
// fields read what is typed into them. A rate typed as a decimal still has to
// reach the engine as the exact pair, and a duration typed as a wall-clock time
// has to survive a rate change untouched — that is the whole of the fix.

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/comp_settings_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/timecode.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

void main() {
  group('the rate field reads a decimal as an exact rate', () {
    test('the NTSC family comes back exact, not as the rounded decimal', () {
      expect(parseRate('23.976'), (24000, 1001));
      expect(parseRate('29.97'), (30000, 1001));
      expect(parseRate('59.94'), (60000, 1001));
      expect(parseRate('119.88'), (120000, 1001));
      expect(parseRate('12.5'), (25, 2));
      expect(parseRate('1000'), (1000, 1));
      expect(parseRate('0.2'), (1, 5));
    });

    test('a unit, a comma, a fraction and two decimals read too', () {
      expect(parseRate('50 fps'), (50, 1));
      expect(parseRate('99999999'), isNull);
      expect(readRate('99999999'), 99999999);
      expect(parseRate('29,97'), (30000, 1001));
      expect(parseRate('23.98'), (24000, 1001));
      expect(parseRate('24000/1001'), (24000, 1001));
      expect(parseRate('100/3'), (100, 3));
      expect(parseRate('0'), isNull);
      expect(parseRate('-24'), isNull);
      expect(parseRate('film'), isNull);
    });
  });

  group('the duration field is a length of time', () {
    test('HH:MM:SS.mmm reads as exact seconds', () {
      final parsed = parseDurationHms('00:00:11.892')!;
      expect((parsed.num.toInt(), parsed.den.toInt()), (2973, 250));
    });
  });

  group('the duration field speaks HH:MM:SS:FF timecode', () {
    test('timecode round-trips at plain, NTSC and high rates', () {
      expect(timecodeOfRate(90, 60, 1), '00:00:01:30');
      // 29.97 counts thirty frames to the second (the Viewer's own rule).
      expect(timecodeOfRate(899, 30000, 1001), '00:00:29:29');
      // A wide rate widens the frames field rather than lying in two digits.
      expect(timecodeOfRate(7135, 600, 1), '00:00:11:535');
      expect(framesOfTimecode('00:00:11:535', 600, 1), 7135);
      expect(framesOfTimecode('00:00:01:30', 60, 1), 90);
    });
  });

  group('the dialogue against the engine', () {
    setUpAll(initEngineForTests);

    testWidgets('Save with nothing changed keeps a length between two frames',
        (tester) async {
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
              duration: const BridgeRational(num: 10, den: 1),
              background: was.background,
              shutterAngle: was.shutterAngle,
              motionBlurSamples: was.motionBlurSamples,
              motionBlurLimit: was.motionBlurLimit));
      comp.setStartTimecode(start: const BridgeRational(num: 1, den: 7));
      final frames = comp.durationFrames();
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => GestureDetector(
            key: const ValueKey('open'),
            behavior: HitTestBehavior.opaque,
            onTap: () => showCompSettingsFrb(context: context, comp: comp),
            child: const SizedBox(width: 200, height: 40),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('comp-apply')));
      await tester.pumpAndSettle();
      expect(comp.durationFrames(), frames);
      expect(comp.getSettings().duration, const BridgeRational(num: 10, den: 1));
      expect(comp.getStartTimecode(), const BridgeRational(num: 1, den: 7));
    });

    testWidgets('automatic duration and typed length undo as one setting', (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newTimeline(name: 'Output');
      comp.addSolidLayer();
      expect(comp.durationFrames(), 300);
      await tester.pumpWidget(hostPanel(
        child: Builder(builder: (context) => GestureDetector(
          key: const ValueKey('open'),
          behavior: HitTestBehavior.opaque,
          onTap: () => showCompSettingsFrb(context: context, comp: comp),
          child: const SizedBox(width: 200, height: 40),
        )),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('comp-automatic-duration')));
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(const ValueKey('comp-duration')), '00:00:10:00');
      await tester.tap(find.byKey(const ValueKey('comp-apply')));
      await tester.pumpAndSettle();
      expect(comp.durationInfo(), (false, 300));
      expect(comp.durationFrames(), 600);
      project.undo();
      expect(comp.durationInfo(), (true, 300));
      expect(comp.durationFrames(), 300);
      project.redo();
      expect(comp.durationFrames(), 600);
    });

    /// **The regression this dialogue exists to fix.** Change only the rate and
    /// press Save: the comp must keep its length and its layers their timing.
    /// The old dialogue wrote yesterday's frame *count* back at the new rate,
    /// which halved or doubled the comp under layers that had not moved.
    testWidgets('changing only the rate does not retime the comp',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final was = comp.getSettings();
      comp.setSettings(
          settings: BridgeCompSettings(
              name: was.name,
              width: was.width,
              height: was.height,
              fpsNum: 60,
              fpsDen: 1,
              duration: const BridgeRational(num: 59, den: 5),
              background: was.background,
              shutterAngle: was.shutterAngle,
              motionBlurSamples: was.motionBlurSamples,
              motionBlurLimit: was.motionBlurLimit));
      comp.addSolidLayer();
      final spanBefore = comp.getLayers().single.getSpan();

      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => GestureDetector(
            key: const ValueKey('open'),
            behavior: HitTestBehavior.opaque,
            onTap: () => showCompSettingsFrb(context: context, comp: comp),
            child: const SizedBox(width: 200, height: 40),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();

      expect(find.text('00:00:11:48'), findsOneWidget,
          reason: 'the duration opens as timecode at the comp rate');

      final rate = find.byKey(const ValueKey('comp-fps'));
      await tester.tap(rate);
      await tester.pump();
      await tester.enterText(
          find.descendant(of: rate, matching: find.byType(EditableText)),
          '30');
      await tester.tap(find.byKey(const ValueKey('comp-apply')));
      await tester.pumpAndSettle();

      final after = comp.getSettings();
      expect((after.fpsNum, after.fpsDen), (30, 1));
      expect(after.duration, const BridgeRational(num: 59, den: 5),
          reason: 'still 11.8 seconds long');
      expect(comp.durationFrames(), 354,
          reason: 'the same 11.8 seconds, counted half as finely');
      expect(comp.getLayers().single.getSpan(), spanBefore,
          reason: 'the layer occupies the same time — the rate is not a speed');
    });

    testWidgets('a rate that is not on the list is kept as it was saved',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Old');
      final rate = find.byKey(const ValueKey('comp-fps'));
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => GestureDetector(
            key: const ValueKey('open'),
            behavior: HitTestBehavior.opaque,
            onTap: () => showCompSettingsFrb(context: context, comp: comp),
            child: const SizedBox(width: 200, height: 40),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
      ));
      for (final old in const [(2997, 125), (24000, 1001), (1000000, 33367)]) {
        final was = comp.getSettings();
        comp.setSettings(
            settings: BridgeCompSettings(
                name: was.name,
                width: was.width,
                height: was.height,
                fpsNum: old.$1,
                fpsDen: old.$2,
                duration: was.duration,
                background: was.background,
                shutterAngle: was.shutterAngle,
                motionBlurSamples: was.motionBlurSamples,
                motionBlurLimit: was.motionBlurLimit));
        await tester.tap(find.byKey(const ValueKey('open')));
        await tester.pumpAndSettle();
        await tester.tap(rate);
        await tester.pumpAndSettle();
        await tester.enterText(
            find.byKey(const ValueKey('comp-name')), 'New ${old.$1}');
        await tester.tap(find.byKey(const ValueKey('comp-apply')));
        await tester.pumpAndSettle();
        final now = comp.getSettings();
        expect((now.name, now.fpsNum, now.fpsDen),
            ('New ${old.$1}', old.$1, old.$2));
      }
    });
  });

  group('Starting a composition on tracks (frb)', () {
    setUpAll(initEngineForTests);

    testWidgets('New composition shuts with the project it was for',
        (tester) async {
      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => GestureDetector(
            key: const ValueKey('open'),
            behavior: HitTestBehavior.opaque,
            onTap: () => p.state.newComposition(context),
            child: const SizedBox(width: 200, height: 40),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1000, 800),
      ));
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();
      final create = find.byKey(const ValueKey('comp-apply'));
      expect(create, findsOneWidget);

      await tester.runAsync(() => p.state.newProject(ask: false));
      await tester.pumpAndSettle();
      expect(create, findsNothing);
      expect(tester.takeException(), isNull);
    });

    testWidgets('the tick is remembered, and only it changes the workspace',
        (tester) async {
      tester.view.physicalSize = const Size(1000, 800);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      final workspace = p.uiState.workspace;
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => GestureDetector(
            key: const ValueKey('open'),
            behavior: HitTestBehavior.opaque,
            onTap: () => p.state.newComposition(context),
            child: const SizedBox(width: 200, height: 40),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1000, 800),
      ));
      final tick = find.byKey(const ValueKey('comp-start-in-cut'));
      Future<void> make({required bool opensOn, bool press = false}) async {
        await tester.tap(find.byKey(const ValueKey('open')));
        await tester.pumpAndSettle();
        expect(tester.widget<HouseCheckbox>(tick).value, opensOn);
        if (press) {
          await tester.tap(tick);
          await tester.pumpAndSettle();
        }
        await tester.tap(find.byKey(const ValueKey('comp-apply')));
        await tester.pumpAndSettle();
      }

      workspace.applyWorkspacePreset(WorkspacePreset.colour);
      await make(opensOn: false);
      expect(workspace.activePreset, WorkspacePreset.colour);

      await make(opensOn: false, press: true);
      expect(workspace.activePreset, WorkspacePreset.cut);
      expect(workspace.toJson()['start_in_cut'], isTrue);

      workspace.applyWorkspacePreset(WorkspacePreset.colour);
      await make(opensOn: true);
      expect(workspace.activePreset, WorkspacePreset.cut);

      await make(opensOn: true, press: true);
      expect(workspace.activePreset, WorkspacePreset.edit);
      await make(opensOn: false);
      expect(workspace.activePreset, WorkspacePreset.edit);
    });
  }, skip: !engineAvailable);

  /// The dialog measured against its own drawing. It is the same popup
  /// the export dialog is built from, at its own width and with its own row:
  /// a 110px label column, 12 after it, rows of 30.
  group('New composition metrics (frb)', () {
    setUpAll(initEngineForTests);

    testWidgets('the shutter the dialog sets is the comp\'s own',
        (tester) async {
      tester.view.physicalSize = const Size(1000, 800);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      CompositionReference? made;
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => GestureDetector(
            key: const ValueKey('open'),
            behavior: HitTestBehavior.opaque,
            onTap: () async => made = await showNewCompositionFrb(
                context: context, project: p.state.project!),
            child: const SizedBox(width: 200, height: 40),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1000, 800),
      ));
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();

      // Scrubbed the way a mouse does it: a plain drag is one unit a pixel.
      final gesture = await tester.startGesture(
        tester.getCenter(find.byKey(const ValueKey('comp-samples'))),
        kind: PointerDeviceKind.mouse,
      );
      await gesture.moveBy(const Offset(2, 0));
      await tester.pump();
      await gesture.moveBy(const Offset(8, 0));
      await tester.pump();
      await gesture.moveBy(const Offset(8, 0));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();
      expect(
          (tester.widget(find.byKey(const ValueKey('comp-samples')))
                  as DragValueField)
              .value,
          greaterThan(16),
          reason: 'the field took the scrub');
      await tester.tap(find.byKey(const ValueKey('comp-apply')));
      await tester.pumpAndSettle();

      expect(made, isNotNull, reason: 'the dialog made the comp');
      expect(made!.getSettings().motionBlurSamples, greaterThan(16),
          reason: 'the sample count the dialog was left on is the comp\'s');
    });
  }, skip: !engineAvailable);
}
