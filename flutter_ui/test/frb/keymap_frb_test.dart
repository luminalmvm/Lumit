// Settings → Keymap and the reveal cycle, against the real engine
// (docs/07-UI-SPEC.md §15 and §4.3).
//
// The point of these is that the table and the keyboard are the *same* keymap.
// A settings page that edits a copy would look right in every screenshot and
// change nothing about what the keys do, which is the failure worth a test.

import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/shell/settings_window_frb.dart';
import 'package:lumit_flutter/shell/workspace_shortcut_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/keymap.dart';
import 'package:lumit_flutter/state/viewer_view.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  // Every test here edits the one session keymap, so each starts from the
  // shipped default rather than from whatever the last one left.
  setUp(() => keymapLoadPreset(preset: BridgeKeymapPreset.lumit));
  tearDownAll(() => keymapLoadPreset(preset: BridgeKeymapPreset.lumit));

  group('Settings → Keymap (frb)', () {
    Future<({LumitState state, LumitUiState uiState})> openKeymapPage(
        WidgetTester tester,
        {Locale language = const Locale('en')}) async {
      tester.view.physicalSize = const Size(1400, 1000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final p = freshProject();
      useLocale(language);
      addTearDown(() => useLocale(const Locale('en')));
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('open-settings'),
            onPressed: () => showSettingsWindowFrb(context),
            child: const Text('Open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('open-settings')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('settings-page-shortcuts')));
      await tester.pumpAndSettle();
      return p;
    }

    /// Scroll the settings body until [finder] is built and on screen.
    ///
    /// The table is a lazy list — a few hundred rows, of which the window shows
    /// eight — so a row further down does not exist in the tree until something
    /// scrolls to it. Asserting without this tests the viewport height, not the
    /// table.
    Future<void> reveal(WidgetTester tester, Finder finder) async {
      await tester.scrollUntilVisible(
        finder,
        80,
        scrollable: find
            .descendant(
              of: find.byKey(const ValueKey('settings-body-shortcuts')),
              matching: find.byType(Scrollable),
            )
            .first,
      );
      await tester.pumpAndSettle();
    }

    test('a command with no key is found by its name', () async {
      final keymap = KeymapState();
      final all = [for (final g in keymap.groups) ...g.bindings];
      final bare = all.firstWhere((b) => b.chord.isEmpty);
      keymap.query = bare.description;
      expect([
        for (final g in keymap.visibleGroups)
          for (final b in g.bindings) b.action
      ], contains(bare.action));
    });

    testWidgets('shortcuts are listed and found in the language in use',
        (tester) async {
      final p = await openKeymapPage(tester, language: const Locale('de'));
      await reveal(tester, find.text(l10n.keyPlayOrPause));
      expect(find.text('Anywhere'), findsNothing);
      for (final words in [l10n.keyPlayOrPause, 'Play or pause']) {
        p.uiState.keymap.query = words;
        expect([
          for (final g in p.uiState.keymap.visibleGroups)
            for (final b in g.bindings) b.description
        ], contains('Play or pause'));
      }
    });

    test('resetting a shortcut brings back every key it had', () async {
      const context = BridgeKeyContext.global;
      const action = 'edit.delete.selection';
      await keymapRebind(context: context, action: action, chord: 'F6');
      await keymapResetBinding(context: context, action: action);
      for (final key in ['Delete', 'Backspace']) {
        expect(keymapLookup(context: context, chord: key), action);
      }
    });

    testWidgets('Reset page takes the Vegas drags back too', (tester) async {
      final p = await openKeymapPage(tester);
      p.uiState.workspace.interface.cutVegasDrags = true;
      await tester.tap(find.byKey(const ValueKey('settings-page-timeline')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('settings-page-shortcuts')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('settings-reset-page')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirm-yes')));
      await settleFrb(tester,
          until: () => !p.uiState.workspace.interface.cutVegasDrags);
      expect(p.uiState.workspace.interface.cutVegasDrags, isFalse);
    });

    /// The load-bearing one: clicking a chord and pressing keys changes what
    /// the *keyboard* does, not just what the table says.
    testWidgets('rebinding a row rebinds the key itself', (tester) async {
      final p = await openKeymapPage(tester);
      expect(
        keymapLookup(context: BridgeKeyContext.global, chord: 'Mod+S'),
        'file.save',
      );

      final cell = find.byKey(const ValueKey('keymap-chord-global-file.save'));
      await reveal(tester, cell);
      await tester.tap(cell);
      await tester.pumpAndSettle();
      expect(find.text('Press a shortcut…'), findsOneWidget);

      await tester.sendKeyDownEvent(LogicalKeyboardKey.f5);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.f5);
      await tester.pumpAndSettle();

      expect(
        keymapLookup(context: BridgeKeyContext.global, chord: 'F5'),
        'file.save',
        reason: 'the engine took the new chord',
      );
      expect(
        keymapLookup(context: BridgeKeyContext.global, chord: 'Mod+S'),
        isNull,
        reason: 'and the old one stopped meaning it',
      );
      // The redraw waits on a real event-loop turn: the rebind is a bridge
      // call, and its Future completes on a port message that the widget
      // tester's fake clock never delivers on its own.
      await settleFrb(
        tester,
        until: () => p.uiState.keymap.groups
            .expand((g) => g.bindings)
            .any((b) => b.action == 'file.save' && b.chord == 'F5'),
      );
      await reveal(tester, cell);
      expect(
        find.descendant(of: cell, matching: find.text('F5')),
        findsOneWidget,
        reason: 'the table redrew with the chord the engine took',
      );

      await tester.tap(cell);
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pumpAndSettle();
      expect(
        keymapLookup(context: BridgeKeyContext.global, chord: 'Shift+Delete'),
        'file.save',
      );
    });

    /// **A keymap saved by an older build must not take a new key away**.
    /// This is what actually broke `Ctrl+C` in the owner's app while
    /// every test here passed: a stored keymap replaced the whole map on
    /// start-up, so `edit.copy` — added after that file was written — had no
    /// chord at all. Tests start from the shipped defaults; only a real session
    /// has a file.
    testWidgets('one shortcut box waits at a time', (tester) async {
      await openKeymapPage(tester);
      final cell = find.byKey(const ValueKey('keymap-chord-global-file.save'));
      await reveal(tester, cell);
      await tester.tap(cell);
      await tester.pumpAndSettle();
      final other = find.byWidgetPredicate((w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('keymap-chord-') &&
          w.key != const ValueKey('keymap-chord-global-file.save'));
      await tester.tap(other.hitTestable().first);
      await tester.pumpAndSettle();
      expect(find.text('Press a shortcut…'), findsOneWidget);
    });

    testWidgets('Change shortcut hands back the shortcut it opened with',
        (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
      try {
        final p = freshProject();
        late BuildContext inside;
        await tester.pumpWidget(hostPanel(
          state: p.state,
          uiState: p.uiState,
          child: Builder(builder: (context) {
            inside = context;
            return const SizedBox();
          }),
        ));
        final km = p.uiState.keymap;
        final was = km.rawChordFor('workspace.switch.1');
        expect(was, isNotNull);
        assignWorkspaceShortcutAction(inside, p.state, p.uiState,
            slot: 1, name: 'Edit')!();
        await tester.pumpAndSettle();
        await tester
            .tap(find.byKey(const ValueKey('workspace-shortcut-confirm')));
        await tester.pumpAndSettle();
        await settleFrb(tester, minRounds: 4);
        expect(km.rawChordFor('workspace.switch.1'), was);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    testWidgets('a stored keymap without Copy in it still copies',
        (tester) async {
      final map = jsonDecode(keymapToJson()) as Map<String, dynamic>;
      (map['bindings'] as List<dynamic>).removeWhere((b) =>
          ((b as Map)['action'] as String).startsWith('edit.c') ||
          b['action'] == 'edit.paste');
      unawaited(keymapFromJson(json: jsonEncode(map)));
      await tester.pumpWidget(const SizedBox.shrink());
      await settleFrb(
        tester,
        until: () =>
            keymapLookup(context: BridgeKeyContext.global, chord: 'Mod+C') !=
            null,
      );

      expect(keymapLookup(context: BridgeKeyContext.global, chord: 'Mod+C'),
          'edit.copy',
          reason: 'the stored file is laid over the defaults, not swapped for '
              'them, so an action it never heard of keeps its key');
    });

    testWidgets('the handle modifier is picked under the scroll wheel',
        (tester) async {
      await openKeymapPage(tester);
      final row = find.byKey(const ValueKey('keymap-drag-break-handles'));
      await tester.scrollUntilVisible(
        row,
        600,
        scrollable: find
            .descendant(
              of: find.byKey(const ValueKey('settings-body-shortcuts')),
              matching: find.byType(Scrollable),
            )
            .first,
      );
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Ctrl').last);
      await settleFrb(
        tester,
        until: () => keymapBreakHandles() == BridgeHandleModifier.ctrl,
      );

      expect(keymapBreakHandles(), BridgeHandleModifier.ctrl);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('settings-reset-page')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirm-yes')));
      await settleFrb(
        tester,
        until: () => keymapBreakHandles() == BridgeHandleModifier.alt,
      );
      expect(keymapBreakHandles(), BridgeHandleModifier.alt);
    });
  });

  group('The scroll wheel (frb)', () {
    testWidgets('the Timeline zooms on whichever modifier is set',
        (tester) async {
      tester.view.physicalSize = const Size(1600, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      p.uiState.setSelectedComp(comp);
      // A bridge future only lands on a real event-loop turn.
      await tester.runAsync(() => keymapSetWheel(
          action: BridgeWheelAction.zoomTime,
          modifier: BridgeWheelModifier.alt));
      p.uiState.keymap.refresh();

      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1400, 700),
      ));
      await tester.pumpAndSettle();

      final bar = find.byKey(ValueKey<String>('tl-bar-${layer.internallayerId}'));
      double width() => tester.getRect(bar).width;
      final mouse = TestPointer(1, PointerDeviceKind.mouse);
      Future<void> wheelWith(LogicalKeyboardKey key) async {
        await tester.sendKeyDownEvent(key);
        await tester.sendEventToBinding(mouse.hover(tester.getCenter(bar)));
        await tester.sendEventToBinding(mouse.scroll(const Offset(0, -100)));
        await tester.sendKeyUpEvent(key);
        await tester.pumpAndSettle();
      }

      final before = width();
      await wheelWith(LogicalKeyboardKey.controlLeft);
      expect(width(), moreOrLessEquals(before, epsilon: 0.5),
          reason: 'Ctrl no longer zooms once Alt has the job');

      await wheelWith(LogicalKeyboardKey.altLeft);
      expect(width(), greaterThan(before), reason: 'Alt+wheel zoomed in');
    });
  });

  group('The reveal cycle (frb)', () {
    testWidgets('U reveals keyed rows, UU includes modified rows and UUU restores the view',
        (tester) async {
      tester.view.physicalSize = const Size(1600, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;

      // Opacity is keyed; Rotation is merely changed. Both live under the same
      // Transform heading, which is what makes the two taps tell apart.
      layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          BridgeKeyframe(
              time: comp.timeOfFrame(frame: 0),
              value: 100,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear()),
          BridgeKeyframe(
              time: comp.timeOfFrame(frame: 12),
              value: 0,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear()),
        ]),
      );
      layer.setTransform(
        prop: BridgeTransformProp.rotation,
        value: const BridgeScalar.static_(45),
      );
      p.state.notifyDocumentChanged();

      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1400, 700),
      ));
      await tester.pump();

      Future<void> pressU() async {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.keyU);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.keyU);
        await tester.pump();
      }

      await pressU();
      expect(find.text('Transform'), findsNothing);
      expect(find.text('Opacity'), findsOneWidget,
          reason: 'the keyed property is what U was asked for');
      expect(find.text('Rotation'), findsNothing,
          reason: 'a changed but unkeyed property is not animated, and U opens '
              'down to the keys rather than opening the heading whole');
      expect(find.text('Position'), findsNothing,
          reason: 'nor is an untouched sibling dragged along by the heading');

      await pressU();
      expect(find.text('Rotation'), findsOneWidget);
      expect(find.text('Position'), findsNothing);
      expect(find.text('Opacity'), findsOneWidget,
          reason:
              'the keyed row is still there — UU is a superset, not a swap');

      await pressU();
      expect(find.text('Rotation'), findsNothing);
      expect(find.text('Opacity'), findsNothing);
    });
  });

  /// The Viewer's own commands name keymap actions rather than carrying chords
  /// of their own, which only works if the ids match the engine's. A
  /// typo here would show as a menu row with no shortcut beside it and a chord
  /// that runs nothing — two silent failures rather than one loud one.
  test('an earlier workspace with untouched shortcuts keeps the razor on C',
      () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final settings = Workspace().toJson()..remove('start_in_cut');
    final workspace = Workspace()..applyJson(settings);
    final keys = KeymapState(workspace: workspace);
    for (var n = 0; n < 250 && workspace.keymapJson == null; n++) {
      await Future<void>.delayed(const Duration(milliseconds: 20));
    }
    expect(workspace.keymapJson, isNotNull);
    expect(keys.rawChordFor('cut.tool.razor'), 'C');
    expect((Workspace()..applyJson(workspace.toJson())).earlierShortcuts, isFalse);
  }, skip: !engineAvailable);

  test('a restart shows the shortcuts it is using', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final map = jsonDecode(keymapToJson()) as Map<String, dynamic>;
    for (final b in map['bindings'] as List<dynamic>) {
      if (b['action'] == 'file.save') b['chord'] = 'Mod+Alt+F9';
    }
    for (var n = 0; n < 20; n++) {
      await keymapLoadPreset(preset: BridgeKeymapPreset.lumit);
      final keymap =
          KeymapState(workspace: Workspace()..keymapJson = jsonEncode(map));
      var waits = 0;
      do {
        await Future<void>.delayed(const Duration(milliseconds: 20));
      } while (
          keymap.rawChordFor('file.save') != 'Mod+Alt+F9' && ++waits < 250);
      expect(keymap.rawChordFor('file.save'), 'Mod+Alt+F9');
    }
  }, skip: !engineAvailable);

  test('the Viewer view commands name actions the keymap has', () {
    final actions = {
      for (final group in keymapGroups())
        for (final binding in group.bindings) binding.action,
    };
    for (final zoom in ViewerZoomCommand.values) {
      expect(actions, contains(zoom.action));
    }
    for (final resolution in PreviewResolution.values) {
      // Auto and Third have no chord of their own (docs/07 §15 names three
      // tiers), so `action` is null for them by design — nothing to look up.
      final action = resolution.action;
      if (action == null) continue;
      expect(actions, contains(action));
    }
  }, skip: !engineAvailable);
}
