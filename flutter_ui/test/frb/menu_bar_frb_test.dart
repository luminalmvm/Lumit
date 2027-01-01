// The menu bar on frb, tested against the real engine.
//
// The port landed untested; this is that gap closed. There was almost nothing to
// migrate — v0's menu bar had exactly one test (Composition ▸ Add solid layer, in
// project_placement_test.dart, against a fake bridge) — so these are new
// coverage rather than a translation.
//
// Every document operation here is genuine. See frb_test_support.dart for why
// these are integration tests rather than fake-bridge unit tests, and for the
// fake-async/real-async seam `settleFrb` exists to cross.
//
// **The one ordering constraint.** `openProject` clears the engine's
// process-wide project registry, which invalidates every reference any other
// test is holding. The round-trip test that calls it is therefore last, and
// builds everything it needs within itself.

import 'dart:io';

import 'package:flutter/foundation.dart'
    show debugDefaultTargetPlatformOverride;
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart' show SystemChannels;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/engine_labels.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/shell/profile_chip.dart' show ProBadge;
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeScalar;
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeLayerSwitch;
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/external_links.dart';
import 'package:lumit_flutter/widgets/controls.dart'
    show
        DragValueField,
        FloatSurface,
        HouseTextField,
        markModalMounted, markModalUnmounted;
import 'package:lumit_flutter/state/playhead_drag.dart' show playheadDragged;
import 'package:lumit_flutter/state/viewer_view.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Menu bar (frb)', () {
    /// Mount the menu bar over a fresh engine-backed project, arranged the way
    /// the real shell arranges it.
    ///
    /// The `watch` pair is load-bearing and deliberately mirrors
    /// `_LumitAppViewState` in main.dart: `LumitMenuBarFrb` takes its project as
    /// a constructor argument and reads `LumitUiState` with `context.read`, so it
    /// does not subscribe to either notifier itself — an ancestor that watches
    /// both is what makes Undo/Redo and Composition settings grey and ungrey.
    /// Mounting it bare would test an arrangement that does not ship.
    Future<({LumitState state, LumitUiState uiState})> mount(
      WidgetTester tester, {
      Future<String?> Function()? openPicker,
      Future<String?> Function()? savePicker,
      Future<List<String>> Function()? footagePicker,
      ThemeShape shape = ThemeShape.studio,
    }) async {
      final p = freshProject();
      Object? held;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform, (call) async {
        if (call.method == 'Clipboard.setData') held = call.arguments;
        return call.method == 'Clipboard.getData' ? held : null;
      });
      addTearDown(() => tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, null));
      tester.view.physicalSize = const Size(1000, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        shape: shape,
        density: DensityTokens.forShape(shape, false),
        // Along the top, where the shell puts it. Centred — which is what an
        // overlay entry does with a bar that has no height of its own — the
        // File menu had only half the window beneath it to open into, and
        // `showLumitPopup` pulled it back on screen by sliding it *up over the
        // bar*: correct behaviour for a menu with nowhere to go, and an
        // arrangement that does not ship, in which no heading can be hovered
        // while a menu is open.
        child: Align(
          alignment: Alignment.topLeft,
          child: Builder(builder: (context) {
            final state = context.watch<LumitState>();
            context.watch<LumitUiState>();
            return LumitMenuBarFrb(
              app: state,
              openPicker: openPicker,
              savePicker: savePicker,
              footagePicker: footagePicker,
            );
          }),
        ),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();
      return p;
    }

    /// Open a top-level menu and tap one of its rows.
    ///
    /// Two pumps rather than `pumpAndSettle`: the popup is an overlay entry and
    /// the host disables animation, so one frame each is enough — and
    /// `pumpAndSettle` would spin on anything the engine has left in flight.
    /// Open a menu and pick a row, scrolling to it first.
    ///
    /// The Composition menu is taller than an 800x600 test surface, so it
    /// scrolls — and a row below the fold has to be brought into view before it
    /// can be tapped, which is what a user does with the wheel.
    /// Open [menu] and click [item]. [under] names a submenu to step through
    /// first — Window → Workspaces → Audio.
    Future<void> choose(WidgetTester tester, String menu, String item,
        {String? under}) async {
      await tester.tap(find.byKey(ValueKey<String>('menu-$menu')));
      await tester.pump();
      if (under != null) {
        await tester.tap(find.text(under));
        await tester.pump();
      }
      await tester.ensureVisible(find.text(item));
      await tester.pump();
      await tester.tap(find.text(item));
      await tester.pump();
    }

    testWidgets('the Mac menu bar does nothing under an open window',
        (tester) async {
      await mount(tester);
      var ran = 0;
      final menus = platformMenusFor(
          tester.element(find.byType(LumitMenuBarFrb)), [
        (title: 'Edit', items: () => [MenuEntry('Undo', () => ran++)]),
      ]);
      final undo = menus
          .whereType<PlatformMenu>()
          .singleWhere((m) => m.label == 'Edit')
          .menus
          .expand((group) => group.members)
          .single;
      markModalMounted();
      undo.onSelected!();
      markModalUnmounted();
      expect(ran, 0);
      undo.onSelected!();
      expect(ran, 1);
    });

    Future<void> makeComp(WidgetTester tester) async {
      await choose(tester, 'Composition', 'New composition…');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('comp-apply')));
      await tester.pumpAndSettle();
    }

    testWidgets('the Mac Edit menu acts on the words being typed',
        (tester) async {
      final words = TextEditingController(text: 'Hello');
      final focus = FocusNode();
      addTearDown(words.dispose);
      addTearDown(focus.dispose);
      final p = freshProject();
      var ran = 0;
      await tester.pumpWidget(hostPanel(
        child: HouseTextField(controller: words, focusNode: focus),
        state: p.state,
        uiState: p.uiState,
      ));
      final menus = platformMenusFor(
          tester.element(find.byType(HouseTextField)), [
        (
          title: 'Edit',
          items: () => [
                MenuEntry('Select all', () => ran++, action: 'edit.select.all'),
                MenuEntry('Delete', () => ran++,
                    action: 'edit.delete.selection'),
              ]
        ),
      ]);
      final rows = menus
          .whereType<PlatformMenu>()
          .singleWhere((m) => m.label == 'Edit')
          .menus
          .expand((group) => group.members)
          .toList();
      focus.requestFocus();
      await tester.pump();
      for (final row in rows) {
        row.onSelected!();
        await tester.pump();
      }
      expect(words.text, '');
      expect(ran, 0);
      focus.unfocus();
      await tester.pump();
      rows.first.onSelected!();
      expect(ran, 1);
    });

    testWidgets('Duplicate asks the panel in front first', (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      p.uiState.setSelection([comp.addSolidLayer()]);
      p.uiState.model.refresh();
      var claimed = true;
      p.uiState.duplicateClaim = () => claimed;
      duplicateSelectionFrb(p.state, p.uiState);
      expect(comp.getLayers(), hasLength(1));
      claimed = false;
      duplicateSelectionFrb(p.state, p.uiState);
      expect(comp.getLayers(), hasLength(2));
      p.uiState.duplicateClaim = null;
    });

    testWidgets('effects are taken off the layers that are not locked',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      final layers = [comp.addSolidLayer(), comp.addSolidLayer()];
      for (final layer in layers) {
        layer.addEffect(name: 'blur');
      }
      layers.first.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      removeAllEffects(p.state, p.uiState, [for (final l in layers) (layer:l,clip:null)]);
      expect(layers.map((l) => l.getEffects().length), [1, 0]);
      p.uiState.setSelection([layers.first]);
      p.uiState.setEffectSelection(layers.first, [layers.first.getEffects().single.getInfo().id]);
      cutSelectionFrb(p.state, p.uiState);
      expect(layers.first.getEffects(), hasLength(1));
    });

    testWidgets('pasted effects skip a locked layer and say so',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      final from = comp.addSolidLayer()..addEffect(name: 'blur');
      p.uiState.copyEffectsToClipboard(from.copyEffects(
          effects: [from.getEffects().single.getInfo().id]));
      final locked = comp.addSolidLayer();
      final open = comp.addSolidLayer();
      locked.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      p.uiState.setSelection([locked]);
      expect(await pasteSelectionFrb(p.state, p.uiState, comp, locked), isTrue);
      expect(p.state.notice.value?.message, l10n.layerIsLocked);
      expect(locked.getEffects(), isEmpty);

      pasteEffectsToTargets(p.state, [
        (layer: locked, clip: null),
        (layer: open, clip: null),
      ], p.uiState.clipboard.text!, 0);
      expect(open.getEffects(), hasLength(1));
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
    });

    /// Dismiss an open menu through its full-screen barrier, without choosing
    /// anything.
    /// Well below the menus, and inside the 800x600 test surface — a tap outside
    /// it is not delivered at all, so the menu would silently stay open.
    Future<void> dismiss(WidgetTester tester) async {
      await tester.tapAt(const Offset(400, 500));
      await tester.pump();
    }

    /// Every item in the project, folders flattened — a composition is filed
    /// into the Compositions auto-folder, so it is never one of the roots.
    List<ItemReference> allItems(LumitState state) {
      List<ItemReference> walk(List<ItemReference> items) => [
            for (final i in items) ...[
              i,
              if (i is ItemReference_Folder) ...walk(i.field0.getChildren()),
            ]
          ];
      return walk(state.project?.getItems() ?? const []);
    }

    /// The startup race the 2026-08-25 run log caught: openProject clears the
    /// engine's registry before _adopt lands the new reference, so a rebuild
    /// inside that window builds the bar with a project every call refuses.
    /// The bar must build disabled rather than throw (the same answer a null
    /// project gets).
    testWidgets('a dead project reference builds the bar, not an error',
        (tester) async {
      final p = await mount(tester);
      p.state.project!.close();
      await tester.pump();
      // A selection notification is what rebuilt the bar in the wild. A new
      // list instance, because an identical value does not notify.
      p.uiState.selectedLayers.value = List.of(p.uiState.selectedLayers.value);
      await tester.pump();
      expect(tester.takeException(), isNull,
          reason: 'a dead reference reads as no project, not as a throw');
      expect(find.byKey(const ValueKey('menu-File')), findsOneWidget);
      p.state.project = null; // the teardown close would throw the same way
    });

    testWidgets('Copy and Paste carry a layer, landing it at the playhead',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      final source = comp.addSolidLayer();
      source.rename(name: 'Hero');
      source.addEffect(name: 'blur');
      p.uiState.setSelection([source]);
      await tester.pump();

      await choose(tester, 'Edit', 'Copy');
      p.uiState.playheadFrame.value = 30;
      await choose(tester, 'Edit', 'Paste');
      await tester.pump();

      final layers = comp.getLayers();
      expect(layers.length, 2, reason: 'the paste made a second layer');
      final pasted = p.uiState.selectedLayer.value!;
      expect(pasted.internallayerId, isNot(source.internallayerId),
          reason: 'and selected it, as every editor does');
      expect(pasted.getName(), 'Hero 2', reason: 'numbered, not shared');
      expect(pasted.getEffects().length, 1, reason: 'and so does the stack');
      final settings = comp.getSettings();
      final atFrame30 = 30 * settings.fpsDen / settings.fpsNum;
      final span = pasted.getSpan();
      expect(span.inPoint.num / span.inPoint.den, closeTo(atFrame30, 1e-9),
          reason: 'the in point lands on the playhead');

      p.uiState.workspace.interface.pasteLayersAtOriginalTime = true;
      p.uiState.playheadFrame.value = 60;
      await choose(tester, 'Edit', 'Paste');
      await tester.pump();
      final atOriginal = p.uiState.selectedLayer.value!.getSpan();
      expect(atOriginal.inPoint.num, 0,
          reason: 'with the setting on it keeps the time it was copied at');
    });

    testWidgets('Delete takes what a panel has picked before the layer',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      p.uiState.setSelection([comp.addSolidLayer()]);
      var claimed = true;
      p.uiState.deleteClaim = () => claimed;
      await tester.pump();
      Future<void> delete() async {
        await tester.tap(find.byKey(const ValueKey<String>('menu-Edit')));
        await tester.pump();
        await tester.tap(find.text('Delete').first);
        await tester.pump();
      }

      await delete();
      expect(comp.getLayers(), hasLength(1));

      claimed = false;
      await delete();
      expect(comp.getLayers(), isEmpty);
    });

    testWidgets('Cut copies the layer before removing it', (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      final source = comp.addSolidLayer();
      p.uiState.setSelection([source]);
      await tester.pump();

      await choose(tester, 'Edit', 'Cut');
      await tester.pump();
      expect(comp.getLayers(), isEmpty, reason: 'the layer went');

      await choose(tester, 'Edit', 'Paste');
      await tester.pump();
      expect(comp.getLayers().length, 1,
          reason: 'and came back, so Cut did copy before deleting');
    });

    testWidgets('the layer console applies an effect to the primary layer only',
        (tester) async {
      final p = await mount(tester);
      final comp = p.state.project!.newComposition(name: 'Scene');
      final a = comp.addSolidLayer();
      final b = comp.addSolidLayer();
      p.uiState
        ..setSelectedComp(comp)
        ..setSelection([a, b]);
      await tester.pump();

      p.uiState.requestConsole();
      await tester.pumpAndSettle();
      await tester.enterText(
          find.byKey(const ValueKey('fx-console-query')), 'Gaussian blur');
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey('fx-console-item-Gaussian blur')));
      await tester.pumpAndSettle();

      expect(a.getEffects().single.name(), 'blur');
      expect(b.getEffects(), isEmpty,
          reason: 'the primary layer alone, not every selected layer');
    });

    testWidgets('Undo and Redo grey out with the document history',
        (tester) async {
      final p = await mount(tester);
      final t = LumitTheme.forScheme(LumitColorScheme.dark, ThemeShape.studio);

      Color? colourOf(String label) =>
          tester.widget<Text>(find.text(label)).style?.color;

      await tester.tap(find.byKey(const ValueKey<String>('menu-Edit')));
      await tester.pump();
      expect(colourOf('Undo'), t.textDisabled);
      expect(colourOf('Redo'), t.textDisabled);
      await dismiss(tester);

      await makeComp(tester);
      expect(p.state.project!.history().canUndo, isTrue);
      final step = engineLabel(p.state.project!.historyEntries().last.name);

      await tester.tap(find.byKey(const ValueKey<String>('menu-Edit')));
      await tester.pump();
      expect(colourOf('Undo $step'), isNot(t.textDisabled),
          reason:
              'an item you can see is disabled tells you the document state');
      await tester.tap(find.text('Undo $step'));
      await tester.pump();

      expect(p.state.project!.getItems(), isEmpty,
          reason: 'Undo reached the engine, not just the menu');
      expect(p.state.project!.history().canRedo, isTrue);

      await tester.tap(find.byKey(const ValueKey<String>('menu-Edit')));
      await tester.pump();
      expect(colourOf('Undo'), t.textDisabled);
      expect(colourOf('Redo $step'), isNot(t.textDisabled));
      await tester.tap(find.text('Redo $step'));
      await tester.pump();

      expect(allItems(p.state).whereType<ItemReference_Composition>().length, 1,
          reason: 'Redo put it back');
    });

    testWidgets('a row for Pro wears the badge, and opens',
        (tester) async {
      final p = await mount(tester);
      final t = LumitTheme.forScheme(LumitColorScheme.dark, ThemeShape.studio);
      final row =
          find.byKey(const ValueKey<String>('menu-row-Previews…'));
      Finder badge() =>
          find.descendant(of: row, matching: find.byType(ProBadge));

      await tester.tap(find.byKey(const ValueKey<String>('menu-File')));
      await tester.pump();
      expect(badge(), findsOneWidget);
      // An ordinary row, not a greyed one: it opens the Lumit Pro window,
      // led by what was asked for.
      expect(tester.widget<Text>(find.text('Previews…')).style?.color,
          isNot(t.textDisabled));
      await tester.tap(row);
      await tester.pump();
      expect(find.byKey(const ValueKey('pro-focus-previews')), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('pro-close')));
      await tester.pump();

      p.uiState.account.account =
          const CloudAccount(id: '1', email: '', name: '', pro: true);
      await tester.tap(find.byKey(const ValueKey<String>('menu-File')));
      await tester.pump();
      expect(badge(), findsNothing);
      expect(tester.widget<Text>(find.text('Previews…')).style?.color,
          isNot(t.textDisabled));
      await dismiss(tester);
    });

    /// On macOS the whole tree goes to the system, every row with its
    /// enablement read from the engine. It is read when something it shows
    /// changes and kept, so a rebuild of the bar asks the engine nothing: the
    /// same rows are handed over, which is also what stops `PlatformMenuBar`
    /// sending the system its menus again.
    testWidgets('the macOS menus are read on a change, not on a rebuild',
        (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
      try {
        final p = await mount(tester);
        List<PlatformMenuItem> menus() =>
            tester.widget<PlatformMenuBar>(find.byType(PlatformMenuBar)).menus;
        Iterable<PlatformMenuItem> under(List<PlatformMenuItem> rows) =>
            rows.expand((row) => [
                  row,
                  if (row is PlatformMenu) ...under(row.menus),
                  ...under(row.members),
                ]);
        PlatformMenuItem undo() =>
            under(menus()).firstWhere((row) => row.label.startsWith('Undo'));

        final kept = menus();
        expect(kept, isNotEmpty);
        expect(undo().onSelected, isNull, reason: 'nothing to undo yet');

        tester.element(find.byType(LumitMenuBarFrb)).markNeedsBuild();
        await tester.pump();
        expect(identical(menus(), kept), isTrue,
            reason: 'a rebuild hands over what was read, and reads nothing');

        p.state.project!.newFolder(name: 'Footage');
        p.state.notifyDocumentChanged();
        await tester.pump();
        expect(identical(menus(), kept), isFalse);
        expect(undo().onSelected, isNotNull,
            reason: 'Undo lights up with the edit');

        final afterEdit = menus();
        p.state.project!.newFolder(name: 'Sound');
        p.state.notifyDocumentChanged();
        await tester.pump();
        await tester.pump();
        expect(identical(menus(), afterEdit), isTrue,
            reason: 'every row says what it said, so the system hears nothing');
        final had = p.state.project!.getItems().length;
        undo().onSelected!();
        expect(p.state.project!.getItems(), hasLength(had - 1),
            reason: 'and a row still does what it would do now');
        await tester.pump();

        final comp = p.state.project!.newComposition(name: 'Main');
        p.uiState.setSelectedComp(comp);
        comp.addSolidLayer();
        p.state.notifyDocumentChanged();
        await tester.pump();
        await tester.pump();
        final unselected = menus();
        p.uiState.selectedLayers.value = [p.uiState.model.layers.first.layer];
        // Twice: the read follows the notification by a microtask, and with
        // nothing else asking for a frame the first pump is what runs it.
        await tester.pump();
        await tester.pump();
        expect(identical(menus(), unselected), isFalse,
            reason: 'the Layer menu lights up with a layer picked');

        PlatformMenuItem row(String label) =>
            under(menus()).lastWhere((row) => row.label == label);
        p.uiState.selectedLayers.value = const [];
        await tester.pump();
        await tester.pump();
        expect(row('Copy').onSelected, isNull);
        p.uiState.selectedEffects.value = [
          UuidValue.fromString(const Uuid().v4())
        ];
        await tester.pump();
        await tester.pump();
        expect(row('Copy').onSelected, isNotNull,
            reason: 'Copy lights up with an effect picked');

        final layer = p.uiState.model.layers.first.layer;
        p.uiState.selectedEffects.value = const [];
        p.uiState.selectedLayers.value = [layer];
        await tester.pump();
        p.uiState.playheadFrame.value = 7;
        await tester.pump(const Duration(milliseconds: 150));
        await tester.pump();
        row('Add at playhead').onSelected!();
        expect(layer.getInfo().markers.single.frame.toInt(), 7,
            reason: 'a row acts at the frame the playhead came to rest on');
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    /// The system's menu draws no badge, so there a row for Pro says so in
    /// words, and says it no longer once the account has Pro.
    testWidgets('a macOS row for Pro says (Pro) to an account without it',
        (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
      try {
        final p = await mount(tester);
        Iterable<String> labels(List<PlatformMenuItem> rows) =>
            rows.expand((row) => [
                  row.label,
                  if (row is PlatformMenu) ...labels(row.menus),
                  ...labels(row.members),
                ]);
        Iterable<String> all() => labels(
            tester.widget<PlatformMenuBar>(find.byType(PlatformMenuBar)).menus);

        expect(all(), contains('Previews… (Pro)'));
        expect(all(), isNot(contains('Previews…')));

        p.uiState.account.account =
            const CloudAccount(id: '1', email: '', name: '', pro: true);
        // ignore: invalid_use_of_protected_member, invalid_use_of_visible_for_testing_member
        p.uiState.account.notifyListeners();
        // Twice: the read follows the notification by a microtask.
        await tester.pump();
        await tester.pump();
        expect(all(), contains('Previews…'));
        expect(all(), isNot(contains('Previews… (Pro)')));
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    testWidgets(
        'Save prompts once, then saves in place; Save as always prompts',
        (tester) async {
      final dir = Directory.systemTemp.createTempSync('lumit-menu-save');
      final first = '${dir.path}/first.lum';
      final second = '${dir.path}/second.lum';

      var prompts = 0;
      final picks = <String>[first, second];
      final p = await mount(
        tester,
        savePicker: () async {
          prompts++;
          return picks.removeAt(0);
        },
      );
      await makeComp(tester);

      await choose(tester, 'File', 'Save');
      await settleFrb(tester,
          until: () => p.state.project!.path() == first);
      expect(prompts, 1);
      expect(File(first).existsSync(), isTrue);
      expect(p.state.project!.path(), first);

      await choose(tester, 'File', 'Save');
      await settleFrb(tester);
      expect(prompts, 1,
          reason: 'a project with a path is saved, not asked about');

      await choose(tester, 'File', 'Save as…');
      await settleFrb(tester,
          until: () => p.state.project!.path() == second);
      expect(prompts, 2);
      expect(File(second).existsSync(), isTrue);
      expect(p.state.project!.path(), second);
    });

    // LAST: `openProject` clears the engine's project registry, so every
    // reference held by an earlier test dies here. Nothing may run after it.
    testWidgets('a saved project opens again with its contents intact',
        (tester) async {
      final dir = Directory.systemTemp.createTempSync('lumit-menu-roundtrip');
      final path = '${dir.path}/round.lum';

      final p = await mount(
        tester,
        savePicker: () async => path,
        openPicker: () async => path,
        footagePicker: () async => ['C:/clips/hero.mov'],
      );
      await makeComp(tester);
      await choose(tester, 'File', 'Import footage…');
      await tester.pump();
      await choose(tester, 'File', 'Save');
      await settleFrb(tester, until: () => File(path).existsSync());
      expect(File(path).existsSync(), isTrue,
          reason: 'nothing to open otherwise');

      await choose(tester, 'File', 'New');
      await tester.pump();
      expect(p.state.project!.getItems(), isEmpty);

      // Reading the document is an async frb call now, so the open lands on
      // settleFrb's real event-loop turns rather than on a pump. Adoption is
      // what is being waited for: the held reference is another project's.
      final before = p.state.project;
      await choose(tester, 'File', 'Open project…');
      await settleFrb(tester, until: () => !identical(p.state.project, before));

      final names = allItems(p.state).map((i) => i.name()).toList();
      expect(names, contains('hero.mov'));
      expect(names, contains('Comp 1'),
          reason: 'the composition came back, filed where it was');
    });
    testWidgets('Layer ▸ New creates every kind of layer', (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;

      for (final item in [
        'Solid…',
        'Text',
        'Camera',
        'Adjustment',
        'Insert video track',
        'Insert audio track',
      ]) {
        final before = comp.getLayers().length;
        await choose(tester, 'Layer', item, under: 'New');
        await tester.pump();
        if (item == 'Solid…') {
          await tester.pumpAndSettle();
          tester
              .widget<DragValueField>(
                  find.byKey(const ValueKey('layer-settings-width')))
              .onChanged(200);
          await tester.tap(find.byKey(const ValueKey('layer-settings-confirm')));
          await tester.pumpAndSettle();
          expect(comp.getLayers().first.getTransform().anchorX,
              const BridgeScalar.static_(100),
              reason: 'a narrow solid sits in the middle');
        }
        expect(comp.getLayers(), hasLength(before + 1),
            reason: '$item added one');
      }
    });

    testWidgets('Layer ▸ Create turns a text layer into shapes and into points',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      final text = comp.addTextLayer();
      p.uiState.setSelection([text]);
      await tester.pump();

      await choose(tester, 'Layer', 'Shapes from text', under: 'Create');
      await settleFrb(tester, until: () => comp.getLayers().length == 2);
      expect(comp.getLayers(), hasLength(2), reason: 'a copy beside it');
      expect(text.getText()!.text, 'Text',
          reason: 'the original is kept, still saying what it said');

      await choose(tester, 'Layer', 'Points from text', under: 'Create');
      await settleFrb(tester, until: () => comp.getLayers().length == 3);
      expect(comp.getLayers(), hasLength(3));
      expect(
          comp
              .getLayers()
              .any((l) => l.getEffects().any((e) => e.name() == 'emit_from_image')),
          isTrue,
          reason: 'the points copy emits from the words');
    });

    testWidgets('Add marker at playhead marks the fronted comp',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;
      p.uiState.playheadFrame.value = 30;

      await choose(tester, 'Composition', 'Add marker at playhead');
      await tester.pump();

      expect(comp.getMarkers(), hasLength(1));
      expect(comp.frameAtTime(time: comp.getMarkers().single.time), 30,
          reason: 'it landed on the playhead, not at zero');
    });

    testWidgets('the palette carries effects, comps and panels',
        (tester) async {
      final p = await mount(tester);
      final comp = p.state.project!.newComposition(name: 'Scene beta');
      final layer = comp.addSolidLayer();
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      await tester.pump();

      await choose(tester, 'Window', 'Command palette…');
      await tester.pump();

      final query = find.byKey(const ValueKey('palette-query'));
      expect(
          tester
              .widget<EditableText>(find.descendant(
                  of: query, matching: find.byType(EditableText)))
              .focusNode
              .hasFocus,
          isTrue,
          reason: 'typing goes straight into the search');

      // Each category surfaces under its badge when searched for (the list
      // is lazy, so the badges are asserted where their rows are on screen).
      await tester.enterText(query, 'timeline');
      await tester.pump();
      expect(find.text('Panel'), findsWidgets);

      await tester.enterText(query, 'undo');
      await tester.pump();
      expect(find.text('Ctrl+Z'), findsOneWidget,
          reason: 'undo teaches its real shortcut, and only real ones taught');

      await tester.enterText(query, 'gaussian');
      await tester.pump();
      expect(find.text('Effect'), findsWidgets);
      await tester
          .tap(find.byKey(const ValueKey('palette-item-Gaussian blur')));
      await tester.pumpAndSettle();
      expect(layer.getEffects().single.name(), 'blur');

      await choose(tester, 'Window', 'Command palette…');
      await tester.pump();
      await tester.enterText(
          find.byKey(const ValueKey('palette-query')), 'scene beta');
      await tester.pump();
      expect(find.text('Comp'), findsWidgets);
      await tester.tap(find.byKey(const ValueKey('palette-item-Scene beta')));
      await tester.pumpAndSettle();
      expect(p.uiState.selectedComp?.internalid, comp.internalid);
    });

    testWidgets('the Window menu applies the workspace presets',
        (tester) async {
      final p = await mount(tester);

      await choose(tester, 'Window', 'Nodes', under: 'Workspace');
      await tester.pump();
      expect(panelsIn(p.uiState.split),
          panelsIn(presetLayout(WorkspacePreset.nodes)));
      expect(p.uiState.split.toJson(),
          isNot(presetLayout(WorkspacePreset.colour).toJson()),
          reason: 'the presets are genuinely different arrangements');

      // 'Audio' now names two rows of the Window menu — the workspace under
      // its heading, and the Audio *panel* in the tick list — so this taps
      // the flyout's own row, which is the one on top.
      await tester.tap(find.byKey(const ValueKey<String>('menu-Window')));
      await tester.pump();
      await tester.tap(find.text('Workspace'));
      await tester.pump();
      await tester.tap(find.text('Audio').last);
      await tester.pump();
      expect(p.uiState.split.toJson(),
          presetLayout(WorkspacePreset.audio).toJson());

      await choose(tester, 'Window', 'Reset workspace', under: 'Workspace');
      await tester.pump();
      expect(panelsIn(p.uiState.split),
          panelsIn(presetLayout(WorkspacePreset.audio)));
    });

    /// View ▸ Resolution is a real raster reduction (docs/07 §2.2 item 2): it
    /// changes the `scale` every render request carries, so the engine makes
    /// fewer pixels rather than the panel drawing the same ones smaller.
    testWidgets('View ▸ Resolution changes what the engine is asked for',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      expect(p.uiState.previewResolution, PreviewResolution.full,
          reason: 'Full is the default — comp resolution whatever the '
              'panel happens to be showing');

      // A panel showing a quarter of the comp: Auto follows it, and the fixed
      // tiers do not. That difference is the point of having both.
      p.uiState.reportViewerScale(0.25);
      expect(p.uiState.viewerScale, closeTo(1.0, 1e-9),
          reason: 'the default does not follow the panel down');

      // **The submenu is opened once**: a resolution row is an option
      // row, so it leaves the menu up and the next tier is one tap away. Five
      // tiers, one opening — which is the whole point of the convention.
      await tester.tap(find.byKey(const ValueKey('menu-View')));
      await tester.pump();
      await tester.tap(find.text('Resolution'));
      await tester.pump();

      Future<void> pick(String tier) async {
        await tester.tap(find.text(tier));
        await tester.pump();
      }

      await pick('Half');
      expect(p.uiState.previewResolution, PreviewResolution.half);
      expect(p.uiState.viewerScale, closeTo(0.5, 1e-9),
          reason: 'Half is half of the composition, not of the panel');
      expect(find.text('Quarter'), findsOneWidget,
          reason: 'and the menu is still there to pick the next one from');

      await pick('Quarter');
      expect(p.uiState.viewerScale, closeTo(0.25, 1e-9));

      await pick('Full');
      expect(p.uiState.viewerScale, closeTo(1.0, 1e-9),
          reason: 'Full is comp resolution whatever the panel is showing');

      await pick('Third');
      expect(p.uiState.viewerScale, closeTo(1.0 / 3.0, 1e-9));

      await pick('Auto');
      expect(p.uiState.viewerScale, closeTo(0.25, 1e-9),
          reason: 'and Auto is back to following the panel');

      await pick('Quarter');
      await pick('Full when paused');
      expect(p.uiState.viewerScale, 1, reason: 'nothing is moving');
      expect(p.uiState.playbackScale, closeTo(0.25, 1e-9),
          reason: 'playback and its cache keep the resolution chosen');
      expect(p.uiState.previewResolution, PreviewResolution.quarter);
      playheadDragged(true);
      expect(p.uiState.viewerScale, closeTo(0.25, 1e-9),
          reason: 'a scrub is drawn at the resolution chosen');
      playheadDragged(false);
      expect(p.uiState.viewerScale, 1, reason: 'and sharpens on release');
      p.uiState.playing.value = true;
      expect(p.uiState.viewerScale, closeTo(0.25, 1e-9));
      p.uiState.playing.value = false;

      await pick('Full when paused');
      expect(p.uiState.viewerScale, closeTo(0.25, 1e-9));

      await dismiss(tester);
      expect(find.text('Quarter'), findsNothing,
          reason: 'a click away still takes the menu down');
    });

    /// The Window menu's panel list: ticked when the panel is in the
    /// arrangement, and clicking one adds or drops it. Persistence comes free
    /// — what is stored is the arrangement, and this changes the arrangement.
    ///
    /// **And the menu stays open while you do it**. Panels are ticked
    /// several at a time, so the row is pressed again here without reopening
    /// anything — which is also what proves the tick redraws in place rather
    /// than showing what it said when the menu was raised.
    testWidgets('the Window menu ticks the panels and toggles them',
        (tester) async {
      final p = await mount(tester);
      // Wide enough for the Panels flyout to sit beside the menu rather than
      // over it, where it would take the taps meant for the menu.
      tester.view.physicalSize = const Size(1600, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pump();
      expect(panelsIn(p.uiState.split), contains(Panel.align));

      await choose(tester, 'Window', Panel.align.title, under: 'Panels');
      await tester.pump();
      expect(panelsIn(p.uiState.split), isNot(contains(Panel.align)),
          reason: 'the tick came off and the panel went with it');
      expect(p.uiState.workspace.toJson()['dock'].toString(),
          isNot(contains(Panel.align.name)),
          reason: 'the stored arrangement is what persists it');

      expect(find.text(Panel.align.title), findsOneWidget,
          reason: 'a toggle row leaves the menu up');
      await tester.tap(find.text(Panel.align.title));
      await tester.pump();
      expect(panelsIn(p.uiState.split), contains(Panel.align),
          reason: 'and back again, without opening the menu a second time');

      // A row that is not a toggle still closes it. The pointer goes to the
      // row first, which takes the Panels flyout back off it, as a hand on
      // a mouse would.
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(
          location: tester.getCenter(find.text('Command palette…')));
      await tester.pump(const Duration(milliseconds: 300));
      await tester.tap(find.text('Command palette…'));
      await tester.pump();
      await mouse.removePointer();
      expect(
          find.descendant(
              of: find.byType(FloatSurface),
              matching: find.text(Panel.align.title)),
          findsNothing,
          reason: 'an ordinary command closes the menu as it always did');
      await dismiss(tester);
    });

    test('the launcher refuses anything that is not a web address', () async {
      expect(await launchInDefaultBrowser('file:///etc/passwd'), isFalse);
      expect(await launchInDefaultBrowser('javascript:alert(1)'), isFalse);
      expect(await launchInDefaultBrowser('https://'), isFalse);
      expect(await launchInDefaultBrowser('not a url at all'), isFalse);
    });

    testWidgets('the Effect menu applies to every selected layer',
        (tester) async {
      final p = await mount(tester);
      await makeComp(tester);
      final comp = p.uiState.selectedComp!;

      await choose(tester, 'Effect', 'Gaussian blur', under: 'Blur & sharpen');
      await tester.pump();
      expect(comp.getLayers(), isEmpty);
      expect(find.text('Gaussian blur'), findsOneWidget);
      await dismiss(tester);

      final a = comp.addSolidLayer();
      final b = comp.addSolidLayer();
      p.uiState.setSelection([a, b]);
      await tester.pump();

      await choose(tester, 'Effect', 'Gaussian blur', under: 'Blur & sharpen');
      await tester.pump();
      expect(a.getEffects().single.name(), 'blur');
      expect(b.getEffects().single.name(), 'blur',
          reason: 'every selected layer, as the Layer rows act');
      p.state.undo();
      expect(a.getEffects(), isEmpty);
      expect(b.getEffects(), isEmpty);
    });

  }, skip: !engineAvailable);
}
