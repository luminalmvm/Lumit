// The shell surfaces on frb: Settings, recovery, the command palette.
//
// The Settings window and the recovery dialogue read the engine, so they run
// against it. The palette's ranking is pure and is tested as a function, because
// what matters about it is which command comes first — not how it is drawn.

import 'dart:async';
import 'dart:io';
import 'dart:ui' show AppExitResponse;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart' show LogicalKeyboardKey, MethodChannel;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart' show SegmentOption;
import 'package:lumit_flutter/shell/command_palette_frb.dart';
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/export_session.dart' show openExportPage;
import 'export_harness.dart';
import 'package:lumit_flutter/shell/export_queue_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show saveProjectFrb;
import 'package:lumit_flutter/shell/recovery_dialog_frb.dart';
import 'package:lumit_flutter/shell/settings_window_frb.dart';
import 'package:lumit_flutter/shell/activity.dart';
import 'package:lumit_flutter/shell/status_line_frb.dart';
import 'package:lumit_flutter/shell/unsaved_changes_frb.dart';
import 'package:lumit_flutter/shell/welcome_frb.dart';
import 'package:lumit_flutter/src/rust/api/cache.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/finished.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/retime.dart';
import 'package:lumit_flutter/src/rust/api/addons.dart' show addonsDir;
import 'package:lumit_flutter/src/rust/api/shell.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/state/faults.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);
  // The rows these tests reach live inside the Export window's folds.
  setUp(() => exportOpenSections.addAll(ExportSection.values));

  group('Command palette ranking', () {
    test('a subsequence matches, and an absent letter does not', () {
      expect(paletteScore('nc', 'New composition'), isNotNull,
          reason: 'initials are the point of a palette');
      expect(paletteScore('', 'anything'), 0, reason: 'empty matches all');
      expect(paletteScore('zzz', 'New composition'), isNull);
      expect(paletteScore('NC', 'new composition'), isNotNull,
          reason: 'matching ignores case both ways');
      expect(paletteScore('reset', 'Effect presets'), isNull,
          reason: 'a match starts a word');
      expect(paletteScore('合成设置', '新建合成设置'), isNotNull,
          reason: 'Chinese has no spaces to start a word at');
      expect(paletteScore('precompose', 'Pre-compose…'), isNotNull,
          reason: 'hyphens are left out of the comparison');
    });
  });

  group('Settings window (frb)', () {
    testWidgets('it reads the engine and its buttons reach it', (tester) async {
      final p = freshProject();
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

      expect(find.textContaining('lumit-bridge'), findsNothing);
      expect(find.byKey(const ValueKey('settings-reset-workspace')),
          findsOneWidget);

      await tester
          .tap(find.byKey(const ValueKey('settings-page-previewAndCache')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('settings-tier')), findsOneWidget);
      expect(find.byKey(const ValueKey('settings-cache-used')), findsOneWidget);

      // The budget is a typed number now, not a pick from a list:
      // dragging it changes what the engine holds, not just the label.
      await tester.drag(find.byKey(const ValueKey('settings-cache-budget')),
          const Offset(60, 0));
      await tester.pumpAndSettle();
      // Checked against what the drag asked for, not the budget from before
      // it: the engine sizes the cache to the machine a moment after it
      // starts, so the earlier number can change under the test.
      final asked = p.uiState.workspace.performance.cacheBudgetBytes;
      expect(asked, isNotNull, reason: 'the drag named a budget');
      expect(cacheStats().budgetBytes.toInt(), asked,
          reason: 'the drag reached the engine');

      await tester.tap(find.byKey(const ValueKey('settings-cache-clear')));
      await tester.pump();
      expect(cacheStats().entries.toInt(), 0);

      await tester.tap(find.byKey(const ValueKey('settings-tier-reset')));
      await tester.pump();
      expect(playbackTier().tier, 1);

      // Where the memory has gone, at the foot of the page: the rows
      // above each report one store, and this reports the whole process and
      // what none of them accounts for. Scrolled to, because the page is
      // taller than the window — and a memory report is a thing you go and
      // look for.
      final unaccounted =
          find.byKey(const ValueKey('settings-memory-unaccounted'));
      // The page's own scrollable, named rather than taken as the first in the
      // tree: the title strip's search field carries one of its own.
      await tester.scrollUntilVisible(unaccounted, 200,
          scrollable: find
              .descendant(
                of: find.byKey(const ValueKey('settings-body-previewAndCache')),
                matching: find.byType(Scrollable),
              )
              .first);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('settings-memory-process')),
          findsOneWidget);
      expect(unaccounted, findsOneWidget);
      expect(find.byKey(const ValueKey('settings-memory-gpu')), findsOneWidget);
      expect(find.byKey(const ValueKey('settings-memory-decoders')),
          findsOneWidget);
      // A real number, not a placeholder: the platform under the test answers
      // its own size, so the row shows bytes rather than an em dash.
      expect(
        tester.widget<Text>(unaccounted).data ?? '',
        anyOf(contains('MB'), contains('GB')),
        reason: 'the report is wired to the engine, not a stub',
      );
    });

    /// The disk tier's controls: its budget reaches the engine, and where the
    /// frames go is a choice the settings file remembers (docs/07 §15). The
    /// folder picker itself cannot open in a widget test, so what is checked is
    /// that choosing the custom location offers it — and that the two locations
    /// which need no folder take effect on the spot.
    testWidgets('the disk cache has a budget and a place to live',
        (tester) async {
      final p = freshProject();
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
      await tester
          .tap(find.byKey(const ValueKey('settings-page-previewAndCache')));
      await tester.pumpAndSettle();
      // The page is a lazy list and the disk tier is the last group on it, so
      // it has to be scrolled to before it exists at all.
      await tester.drag(
          find.byKey(const ValueKey('settings-body-previewAndCache')),
          const Offset(0, -400));
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('settings-disk-used')), findsOneWidget);
      final before = diskCacheStats().budgetBytes.toInt();
      await tester.drag(find.byKey(const ValueKey('settings-disk-budget')),
          const Offset(60, 0));
      await tester.pumpAndSettle();
      expect(diskCacheStats().budgetBytes.toInt(), greaterThan(before),
          reason: 'the drag reached the engine');
      expect(p.uiState.workspace.performance.diskBudgetBytes,
          diskCacheStats().budgetBytes.toInt(),
          reason: 'and the settings file remembers it for the next launch');

      // No folder is needed to sit beside the project, so that choice is live
      // immediately and is written down by name.
      await tester.tap(find.byKey(const ValueKey('settings-disk-location')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Beside the project').last);
      await tester.pumpAndSettle();
      expect(p.uiState.workspace.performance.diskCacheLocation,
          BridgeCacheLocation.besideProject.name);

      expect(find.byKey(const ValueKey('settings-disk-folder')), findsNothing);
      await tester.tap(find.byKey(const ValueKey('settings-disk-location')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('A folder I choose').last);
      await tester.pumpAndSettle();
      expect(
          find.byKey(const ValueKey('settings-disk-folder')), findsOneWidget);

      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          const MethodChannel('plugins.flutter.io/file_selector'),
          (call) async => '/a/cache');
      addTearDown(() => tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(
              const MethodChannel('plugins.flutter.io/file_selector'), null));
      await tester.tap(find.byKey(const ValueKey('settings-disk-scope')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('This project').last);
      await tester.pumpAndSettle();
      await settleFrb(tester, until: () => p.state.project!.cacheLocation() != null);
      final own = p.state.project!.cacheLocation();
      expect((own?.location, own?.folder),
          (BridgeCacheLocation.custom, '/a/cache'));

      // Leave the engine on its default, since the location is process-wide.
      setDiskCacheLocation(location: BridgeCacheLocation.appData, folder: '');
    });

    testWidgets('every setting the window hosts is on one of its pages',
        (tester) async {
      const pages = <String, List<String>>{
        'general': [
          'settings-language',
          'settings-reset-workspace',
          'settings-auto-update',
          'settings-check-updates',
        ],
        'appearance': [
          'settings-scheme',
          'settings-shape',
          'settings-lantern-room',
          'settings-customise',
          'settings-themed-splash',
          'settings-theme-duplicate',
          'settings-theme-rename',
          'settings-theme-delete',
          'settings-theme-import',
          'settings-theme-export',
          'settings-ui-scale',
          'settings-ui-scale-value',
          'settings-tooltips',
          'settings-animation',
          'settings-compact',
          'settings-themed-scopes',
          'settings-themed-surround',
          'settings-viewer-bars',
          'settings-tool-bar-position',
          'settings-tool-options-beside',
          'settings-range-sliders',
          'settings-command-box',
          'settings-icon-set',
          'settings-icons-folder',
          'settings-multiwave',
          'settings-waveform-channels',
          'settings-waveform-from-bottom',
        ],
        'timeline': [
          'settings-retime-speed-lens',
          'settings-retime-in-seconds',
          'settings-paste-at-original-time',
          'settings-playhead-stays',
          'settings-new-keyframes',
          'settings-transform-in-fx',
          'settings-easing-in-popup',
          'settings-right-click-node-search',
          'settings-tab-node-search',
          'settings-shift-a-node-search',
        ],
        'viewer': [
          'settings-smooth-zoomed-viewer',
          'settings-show-tone-map',
          'settings-hide-controls-while-playing',
          'settings-invert-orbit-across',
          'settings-invert-orbit-up-down',
        ],
        // The runtime row's own buttons are left out: which of Install, Load
        // and Remove is drawn depends on what the machine running the suite has
        // installed, and `settings_addons_frb_test` asserts that pair instead.
        'addons': [
          'settings-addons',
          'settings-addon-install-from-file',
          'settings-addon-show-folder',
        ],
        'previewAndCache': [
          'settings-playback-mode',
          'settings-tier-reset',
          'settings-cache-budget',
          'settings-cache-clear',
          'settings-vram-budget',
          'settings-vram-clear',
          'settings-disk-budget',
          'settings-disk-location',
          'settings-disk-scope',
          'settings-disk-clear',
        ],
        'shortcuts': [
          'keymap-preset',
          'keymap-import',
          'keymap-export',
        ],
      };

      final p = freshProject();
      tester.view.physicalSize = const Size(1400, 1000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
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

      for (final page in pages.entries) {
        await tester
            .tap(find.byKey(ValueKey<String>('settings-page-${page.key}')));
        await tester.pumpAndSettle();
        for (final control in page.value) {
          final finder = find.byKey(ValueKey<String>(control));
          // The page is a lazy list, so a row below the fold is not built
          // until it is scrolled to. Scroll to it rather than asserting the
          // window happens to be tall enough for every page — which is what
          // it did until the Appearance page grew a row.
          if (finder.evaluate().isEmpty) {
            await tester.scrollUntilVisible(finder, 120,
                scrollable: find.byType(Scrollable).last);
            await tester.pumpAndSettle();
          }
          expect(finder, findsOneWidget,
              reason: '$control belongs to the ${page.key} page');
          // The room row only exists while Lantern is in force, so it is
          // picked on the way past.
          if (control == 'settings-shape') {
            await tester.tap(finder);
            await tester.pumpAndSettle();
            await tester.tap(find.text('Lantern').last);
            await tester.pumpAndSettle();
          }
        }
      }

      expect(find.byKey(const ValueKey('settings-search')), findsOneWidget);
      expect(find.byKey(const ValueKey('settings-reset-page')), findsOneWidget);
      expect(find.byKey(const ValueKey('settings-close')), findsOneWidget);
    });

    testWidgets('the appearance controls change the shell theme',
        (tester) async {
      final p = freshProject();
      expect(p.uiState.scheme, LumitColorScheme.dark);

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

      await tester.tap(find.byKey(const ValueKey('settings-page-appearance')));
      await tester.pumpAndSettle();
      final light = find.byKey(const ValueKey('settings-scheme-light'));
      await tester.ensureVisible(light);
      await tester.pumpAndSettle();
      await tester.tap(light);
      await tester.pumpAndSettle();

      expect(p.uiState.scheme, LumitColorScheme.light);
      expect(p.uiState.theme.mode, isNot(ThemeMode2.dark),
          reason: 'the derived theme follows the choice');

      await tester.ensureVisible(find.byKey(const ValueKey('settings-shape')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('settings-shape')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Lantern').last);
      await tester.pumpAndSettle();
      expect(p.uiState.scheme, LumitColorScheme.light,
          reason: 'picking Lantern never changes the scheme by itself');
    });
  }, skip: !engineAvailable);

  group('Recovery (frb)', () {
    testWidgets('an autosave beside the project offers the three choices',
        (tester) async {
      final p = freshProject();
      p.state.project!.newComposition(name: 'Scene');

      final dir = Directory.systemTemp.createTempSync('lumit-recover-some');
      final path = '${dir.path}/scene.lum';
      p.state.project!.autosave(projectPath: path, keep: 3);
      expect(listAutosaves(project: path), hasLength(1));

      await tester.pumpWidget(hostPanel(
        child: Builder(builder: (context) {
          return HouseButton(
            key: const ValueKey('recover'),
            onPressed: () => showRecoveryDialogFrb(
              context: context,
              state: p.state,
              projectPath: path,
            ),
            child: const Text('Recover'),
          );
        }),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('recover')));
      await tester.pumpAndSettle();

      // The title is a kicker now the dialogue wears the shared frame, and
      // Studio draws a kicker as written.
      expect(find.text('Recover work'), findsOneWidget);
      expect(find.byKey(const ValueKey('recover-journal')), findsOneWidget);
      expect(find.byKey(const ValueKey('recover-autosave')), findsOneWidget);
      expect(find.byKey(const ValueKey('recover-discard')), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('recover-discard')));
      await tester.pumpAndSettle();
      expect(listAutosaves(project: path), hasLength(1));
    });

    testWidgets('Restore all returns the viewer to a journal-only composition',
        (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final saved = project.newComposition(name: 'Saved');
      final dir = Directory.systemTemp.createTempSync('lumit-recovered-viewer');
      addTearDown(() => dir.deleteSync(recursive: true));
      final path = '${dir.path}/scene.lum';
      await tester.runAsync(() => project.save(path: path));
      final recovered = project.newComposition(name: 'Recovered');
      p.uiState.setSelectedComp(recovered, atFrame: 23);
      final session = p.uiState.session();

      p.uiState.setSelectedComp(saved);
      p.uiState.workspace.rememberSession(path, session);
      final opener = GlobalKey();
      await tester.pumpWidget(hostPanel(
        child: SizedBox(key: opener),
        state: p.state,
        uiState: p.uiState,
        size: const Size(700, 600),
      ));
      final choice = showRecoveryDialogFrb(
        context: opener.currentContext!,
        state: p.state,
        projectPath: path,
        crashed: true,
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('recover-journal')));
      await settleFrb(tester,
          until: () =>
              p.uiState.selectedComp?.internalid == recovered.internalid);
      expect(await choice, RecoveryChoice.journal);
      expect(p.uiState.selectedComp?.internalid, recovered.internalid);
      expect(p.uiState.playheadFrame.value, 23);
    });

    Future<(File, Object, ({LumitState state, LumitUiState uiState}))>
        crashNeverSaved(WidgetTester tester) async {
      final p = freshProject();
      final lost = p.state.project!;
      final scene = lost.newComposition(name: 'Scene').internalid;
      expect(lost.endedBadly(), isTrue);
      final data = Directory(addonsDir()!).parent;
      final start = (Platform.isWindows ? data.parent : data)
          .listSync(recursive: true)
          .whereType<File>()
          .where((f) => f.path.endsWith('unsaved.lum'))
          .reduce((a, b) =>
              a.lastModifiedSync().isAfter(b.lastModifiedSync()) ? a : b);
      final folder = start.parent;
      final held = {
        for (final f in folder.listSync().whereType<File>())
          if (!f.path.endsWith('.lock')) f.path: f.readAsBytesSync()
      };
      lost.close();
      expect(start.existsSync(), isFalse);
      folder.createSync(recursive: true);
      held.forEach((path, bytes) => File(path).writeAsBytesSync(bytes));
      return (start, scene, freshProject());
    }

    testWidgets('a project that was never saved comes back after a crash',
        (tester) async {
      final (_, scene, after) = await crashNeverSaved(tester);
      final left = await tester.runAsync(neverSavedLeft);
      expect(left, isNotNull);
      final opener = GlobalKey();
      await tester.pumpWidget(hostPanel(
        child: SizedBox(key: opener),
        state: after.state,
        uiState: after.uiState,
        size: const Size(700, 600),
      ));
      RecoveryChoice? chosen;
      unawaited(showRecoveryDialogFrb(
        context: opener.currentContext!,
        state: after.state,
        projectPath: left!,
        crashed: true,
        neverSaved: true,
      ).then((choice) => chosen = choice));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('recover-autosave')), findsNothing);
      await tester.tap(find.byKey(const ValueKey('recover-journal')));
      List<Object> comps() =>
          [for (final comp in after.state.comps()) comp.$1.internalid];
      await settleFrb(tester, until: () => chosen != null);
      expect(chosen, RecoveryChoice.journal);
      expect(comps(), [scene]);
      expect(after.state.project!.path(), isNull);
      expect(after.state.holdsUnsaved, isTrue);
    });

    testWidgets('closing the window keeps a project that was never saved',
        (tester) async {
      final (start, _, after) = await crashNeverSaved(tester);
      final left = await tester.runAsync(neverSavedLeft);
      final edits = File('${start.parent.path}/ops.jsonl');
      final recorded = edits.readAsStringSync();
      final opener = GlobalKey();
      await tester.pumpWidget(hostPanel(
        child: SizedBox(key: opener),
        state: after.state,
        uiState: after.uiState,
        size: const Size(700, 600),
      ));
      Future<void> answer(Future<void> Function() act) async {
        final choice = showRecoveryDialogFrb(
          context: opener.currentContext!,
          state: after.state,
          projectPath: left!,
          crashed: true,
          neverSaved: true,
        );
        await tester.pumpAndSettle();
        await act();
        await tester.pumpAndSettle();
        await choice;
      }

      await answer(() => tester.sendKeyEvent(LogicalKeyboardKey.escape));
      expect(start.existsSync(), isTrue);
      expect(edits.readAsStringSync(), recorded);
      await answer(() => tester.tap(find.byKey(const ValueKey('recover-close'))));
      expect(start.existsSync(), isTrue);
      expect(edits.readAsStringSync(), recorded);
      await answer(
          () => tester.tap(find.byKey(const ValueKey('recover-discard'))));
      await settleFrb(tester, until: () => !start.existsSync());
      expect(start.existsSync(), isFalse);
      expect(edits.existsSync(), isFalse);
    });

    /// Each button is its own answer, and the close mark is none of
    /// them — the shape changed, what the dialogue can answer did not.
    ///
    /// *Restore Changes* is driven here, with the real turns its replay
    /// needs. Opening an autosave is not: it goes through `state.openProject`,
    /// whose future never completes in a widget test's fake-async zone.
    testWidgets('each button is its own answer', (tester) async {
      // Held outside `run` on purpose. A second `pumpWidget` in one test does
      // not re-root the tree under a modal-capable host, so the opener element
      // — and the closure inside it — is the first run's. The dialogue it
      // raises is freshly built either way, so what it answers is genuine; the
      // answer just has to land somewhere both runs can read.
      RecoveryChoice? choice;

      Future<RecoveryChoice?> run(
        String tempPrefix,
        Future<void> Function() act,
      ) async {
        choice = null;
        final p = freshProject();
        p.state.project!.newComposition(name: 'Scene');
        final dir = Directory.systemTemp.createTempSync(tempPrefix);
        final path = '${dir.path}/scene.lum';
        // A saved file to replay the journal onto — written outside the fake
        // clock, because saving is a real asynchronous call — and an autosave
        // beside it so the dialogue has something to offer at all.
        await tester.runAsync(() => p.state.project!.save(path: path));
        p.state.project!.autosave(projectPath: path, keep: 3);

        await tester.pumpWidget(hostPanel(
          child: Builder(builder: (context) {
            return HouseButton(
              key: const ValueKey('recover'),
              onPressed: () async {
                choice = await showRecoveryDialogFrb(
                  context: context,
                  state: p.state,
                  projectPath: path,
                );
              },
              child: const Text('Recover'),
            );
          }),
          state: p.state,
          uiState: p.uiState,
          size: const Size(700, 600),
        ));
        await tester.pump();
        await tester.tap(find.byKey(const ValueKey('recover')));
        await tester.pumpAndSettle();
        await act();
        await tester.pumpAndSettle();
        return choice;
      }

      expect(
        await run('lumit-recover-journal', () async {
          await tester.tap(find.byKey(const ValueKey('recover-journal')));
          await settleFrb(tester, until: () => choice != null);
        }),
        RecoveryChoice.journal,
      );

      expect(
        await run('lumit-recover-none', () async {
          await tester.tap(find.byKey(const ValueKey('recover-discard')));
        }),
        RecoveryChoice.discard,
      );

      expect(
        await run('lumit-recover-close', () async {
          await tester.tap(find.byKey(const ValueKey('recover-close')));
        }),
        isNull,
      );
    });

    testWidgets('an autosave that will not open leaves the edits to restore',
        (tester) async {
      final p = freshProject();
      final dir = Directory.systemTemp.createTempSync('lumit-recover-bad');
      final path = '${dir.path}/scene.lum';
      await tester.runAsync(() => p.state.project!.save(path: path));
      p.state.project!.newComposition(name: 'Scene');
      final autosave = p.state.project!.autosave(projectPath: path, keep: 3);
      File(autosave).writeAsStringSync('not a project');
      expect(p.state.project!.endedBadly(), isTrue);

      await tester.pumpWidget(hostPanel(
        child: Builder(builder: (context) {
          return HouseButton(
            key: const ValueKey('recover'),
            onPressed: () => showRecoveryDialogFrb(
                context: context,
                state: p.state,
                projectPath: path,
                crashed: true),
            child: const Text('Recover'),
          );
        }),
        state: p.state,
        uiState: p.uiState,
        size: const Size(700, 600),
      ));
      await tester.tap(find.byKey(const ValueKey('recover')));
      await tester.pumpAndSettle();
      final button = find.byKey(const ValueKey('recover-autosave'));
      await tester.tap(button);
      await tester.pump(const Duration(seconds: 1));
      expect(button, findsNothing);
      await settleFrb(tester, until: () => button.evaluate().isNotEmpty);
      expect(button, findsOneWidget);
      expect(p.state.project!.endedBadly(), isTrue);
    });

    testWidgets('saving an autosave asks where to', (tester) async {
      final p = freshProject();
      final dir = Directory.systemTemp.createTempSync('lumit-save-autosave');
      final path = '${dir.path}/scene.lum';
      final copy = '${dir.path}/autosaves/scene.autosave-1.lum';
      Directory('${dir.path}/autosaves').createSync();
      await tester.runAsync(() async {
        await p.state.project!.save(path: copy);
        await saveProjectFrb(p.state, p.uiState, picker: () async => path);
      });
      expect(p.state.project!.path(), path);
      expect(p.uiState.workspace.recentProjects.first, path);
    });
  }, skip: !engineAvailable);

  group('Unsaved changes (frb)', () {
    /// Guards lost work, and a window that can no longer be closed. New, Close
    /// project, Open, an import and quitting all pass the one check in
    /// LumitState, so New, Open and quitting stand for the rest here.
    testWidgets('leaving a project with unsaved changes asks first',
        (tester) async {
      tester.view.physicalSize = const Size(1800, 1100);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final p = freshProject();
      final state = p.state;
      await tester.pumpWidget(hostPanel(
        child: const BootGate(),
        state: state,
        uiState: p.uiState,
      ));
      await tester.pump();
      final question = find.byKey(const ValueKey('unsaved-save'));

      Future<AppExitResponse?> quit() async {
        AppExitResponse? answer;
        tester.binding.handleRequestAppExit().then((a) => answer = a);
        await settleFrb(tester, until: () => answer != null);
        return answer;
      }

      final clean = state.project;
      state.newProject();
      await tester.pump();
      expect(identical(state.project, clean), isFalse);
      expect(question, findsNothing);
      state.busyCancel.value = () {};
      expect(await quit(), AppExitResponse.cancel);
      state.busyCancel.value = null;
      expect(await quit(), AppExitResponse.exit);

      state.project!.newComposition(name: 'Scene');
      final kept = state.project;
      Future<void> cancel() async {
        expect(question, findsOneWidget);
        await tester.tap(find.byKey(const ValueKey('unsaved-cancel')));
        await tester.pumpAndSettle();
        expect(identical(state.project, kept), isTrue);
        expect(kept!.isDirty(), isTrue);
        expect(state.comps(), hasLength(1));
      }

      state.newProject();
      await tester.pumpAndSettle();
      await cancel();

      state.openProject('nowhere.lum');
      await tester.pumpAndSettle();
      await cancel();
      expect(state.opening.value, isFalse);

      AppExitResponse? answer;
      tester.binding.handleRequestAppExit().then((a) => answer = a);
      await tester.pumpAndSettle();
      expect(answer, isNull, reason: 'the window waits for the answer');
      await cancel();
      expect(answer, AppExitResponse.cancel);

      final exporting = Completer<bool>();
      var asked = 0;
      state.askQuitExporting = () {
        asked++;
        return exporting.future;
      };
      final first = tester.binding.handleRequestAppExit();
      expect(await quit(), AppExitResponse.cancel);
      expect(asked, 1);
      exporting.complete(false);
      await tester.pumpAndSettle();
      expect(await first, AppExitResponse.cancel);

      var stopped = 0;
      state.askQuitExporting = () async => true;
      state.stopExporting = () async => stopped++;
      tester.binding.handleRequestAppExit().then((a) => answer = a);
      await tester.pumpAndSettle();
      await cancel();
      expect(stopped, 0);

      final dir = Directory.systemTemp.createTempSync('lumit-unsaved');
      addTearDown(() => dir.deleteSync(recursive: true));
      final path = '${dir.path}/scene.lum';
      String? picked;
      final gate = tester.element(find.byType(BootGate));
      state.askUnsaved = () => askUnsavedChangesFrb(gate, state, p.uiState,
          savePicker: () async => picked);
      state.newProject();
      await tester.pumpAndSettle();
      await tester.tap(question);
      await tester.pumpAndSettle();
      expect(identical(state.project, kept), isTrue);
      expect(question, findsNothing);

      picked = path;
      state.newProject();
      await tester.pumpAndSettle();
      // S is Save's key.
      await tester.sendKeyEvent(LogicalKeyboardKey.keyS);
      await settleFrb(tester, until: () => !identical(state.project, kept));
      expect(identical(state.project, kept), isFalse);
      expect(File(path).existsSync(), isTrue);

      state.project!.newComposition(name: 'Scratch');
      answer = null;
      tester.binding.handleRequestAppExit().then((a) => answer = a);
      await tester.pumpAndSettle();
      // D is Discard's key.
      await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
      await settleFrb(tester, until: () => answer != null);
      expect(answer, AppExitResponse.exit);
    });
  }, skip: !engineAvailable);

  group('Top line marks and notices (frb)', () {
    Widget marks({required BridgeExportState Function() poll}) => ActivityHost(
          poll: poll,
          child: const Stack(children: [
            Align(
              alignment: Alignment.topLeft,
              child: Row(mainAxisSize: MainAxisSize.min, children: [
                ProjectMark(),
                ActivityMark(),
              ]),
            ),
            Align(alignment: Alignment.bottomRight, child: NoticeCorner()),
          ]),
        );

    /// The activity mark stays quiet while there is nothing to say, follows
    /// the export through running to its outcome, and offers Cancel only
    /// while something is actually cancellable. Driven through the injected
    /// poll, so no engine has to run a real export.
    ///
    /// The host polls only while an export is live: each start is announced
    /// through [statusLineExportStarted], as the export dialogue and the
    /// snapshot do, and the poll follows the export to its outcome on its
    /// own from there. An idle window makes no bridge calls at all.
    testWidgets('the activity mark follows an export through its states',
        (tester) async {
      var state = const BridgeExportState.idle();
      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        child: marks(poll: () => state),
        state: p.state,
        uiState: p.uiState,
      ));

      await tester.pump(const Duration(milliseconds: 600));
      expect(find.byKey(const ValueKey('activity-ring')), findsNothing,
          reason: 'idle says nothing');

      state = BridgeExportState.running(
          frame: 30, total: 120, encoder: 'x264');
      statusLineExportStarted.value++;
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.byKey(const ValueKey('activity-ring')), findsOneWidget);
      expect(find.text('Exporting'), findsOneWidget);
      expect(find.byKey(const ValueKey('notice-action')), findsOneWidget,
          reason: 'a running export can be cancelled from its notice');
      await tester.tap(find.byKey(const ValueKey('activity-mark')));
      await tester.pump();
      expect(find.textContaining('frame 30 of 120'), findsOneWidget);
      expect(
          find.byKey(const ValueKey('activity-export-cancel')), findsOneWidget,
          reason: 'and from the list under the mark');

      // No new signal: the poll that saw "running" keeps ticking until the
      // export leaves that state, so the outcome arrives on its own.
      state = const BridgeExportState.done(path: 'C:/out/final.mp4');
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.textContaining('Exported to'), findsWidgets);
      expect(find.byKey(const ValueKey('activity-export-cancel')), findsNothing,
          reason: 'nothing to cancel any more');
      expect(find.byKey(const ValueKey('activity-ring')), findsNothing);

      state = const BridgeExportState.failed(error: 'cancelled');
      statusLineExportStarted.value++;
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.text('Export cancelled'), findsWidgets);

      state = const BridgeExportState.failed(
          error: 'ffmpeg: writing to the file: AVERROR(-5): `I/O error`');
      statusLineExportStarted.value++;
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.text(l10n.exportFailed('I/O error')), findsWidgets);
      await tester.pump(const Duration(seconds: 5));
    });

    /// Whether the document is saved. Fails without the engine's `is_dirty`
    /// (saved_revision stamped on save).
    testWidgets('the saved state follows edits and saves', (tester) async {
      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        child: marks(poll: () => const BridgeExportState.idle()),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();

      const dot = ValueKey('status-unsaved-dot');
      expect(find.text('Untitled'), findsOneWidget);
      expect(find.byKey(dot), findsNothing,
          reason: 'a fresh untouched project has nothing to lose');

      // The mark redraws on document notifications rather than a poll, so
      // the edit announces itself the way every edit in the application does.
      p.state.project!.newComposition(name: 'Scene');
      p.state.notifyDocumentChanged();
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.byKey(dot), findsOneWidget);

      final dir = Directory.systemTemp.createTempSync('lumit-status');
      addTearDown(() => dir.deleteSync(recursive: true));
      // Not awaited: save is an async frb call, and its continuation only
      // lands on the real turns settleFrb provides.
      p.state.project!.save(path: '${dir.path}/probe.lum');
      await settleFrb(tester, until: () => !p.state.project!.isDirty());
      p.state.notifyDocumentChanged();
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.text('probe'), findsOneWidget,
          reason: 'the saved file names the project');
      expect(find.byKey(dot), findsNothing,
          reason: 'the save stamped the revision clean');
    });

    testWidgets('an error stays in the corner until closed, a quiet one folds',
        (tester) async {
      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        child: marks(poll: () => const BridgeExportState.idle()),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();
      expect(find.byKey(const ValueKey('notice-message')), findsNothing);

      p.state.postNotice('Open failed: gone.lum',
          error: true, cause: 'no such file');
      await tester.pump();
      expect(find.text('Open failed: gone.lum'), findsOneWidget);
      expect(faultLog().readAsStringSync(),
          contains('Open failed: gone.lum: no such file'),
          reason: 'the cause is kept for a bug report, not shown');
      expect(find.byKey(const ValueKey('activity-unread')), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      expect(find.text('Open failed: gone.lum'), findsOneWidget,
          reason: 'an error waits to be dismissed');

      await tester.tap(find.byKey(const ValueKey('notice-close')));
      await tester.pump();
      expect(find.byKey(const ValueKey('notice-message')), findsNothing,
          reason: 'every notice carries its close button');
      expect(find.byKey(const ValueKey('activity-unread')), findsNothing);

      p.state.postNotice('Preset saved', done: true);
      await tester.pump();
      expect(find.text('Preset saved'), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      expect(find.text('Preset saved'), findsNothing,
          reason: 'a quiet notice folds away by itself');
      expect(p.state.recentNotices.first.message, 'Preset saved',
          reason: 'and stays in the list under the activity mark');
    });
  }, skip: !engineAvailable);

  group('Export dialog (frb)', () {
    Future<CompositionReference> open(
      WidgetTester tester, {
      Future<String?> Function()? picker,
      void Function(LumitState state, CompositionReference comp)? before,
    }) async {
      tester.view.physicalSize = const Size(1200, 1000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      exportDefaultsSet(
        defaults: const BridgeExportDefaults(
          preset: 'YouTube',
          changed: false,
          filenameTemplate: '',
          destination: exportDestinationAsk,
          folder: '',
        ),
      );
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addAdjustmentLayer();
      before?.call(p.state, comp);

      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('open-export'),
            onPressed: () => showExportDialogFrb(
                context: context, comp: comp, picker: picker),
            child: const Text('Open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1200, 1000),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('open-export')));
      await tester.pumpAndSettle();
      return comp;
    }

    /// The dialog's fields default to the composition's own facts: the
    /// frame rate is the comp's, and the span is the work area exactly as the
    /// Timeline set it — already typed, not re-derived by the user.
    testWidgets('the rate and span default to the comp and its work area',
        (tester) async {
      await open(tester, before: (_, comp) {
        comp.setWorkArea(
          span: const BridgeSpan(
            inPoint: BridgeRational(num: 1, den: 1),
            outPoint: BridgeRational(num: 3, den: 1),
            startOffset: BridgeRational(num: 0, den: 1),
          ),
        );
      });

      expect(find.text('Frame rate'), findsOneWidget);
      for (final part in ['Composition', '60']) {
        expect(
            find.descendant(
                of: find.byKey(const ValueKey('export-fps')),
                matching: find.text(part)),
            findsOneWidget,
            reason: "the rate starts as the comp's own 60");
      }
      expect(find.text('Work area · 60–179'), findsOneWidget,
          reason: 'the span starts as the work area the Timeline set');
      expect(find.textContaining('120 frames'), findsOneWidget,
          reason: 'and the footer counts exactly those frames');

      await tester.tap(find.byKey(const ValueKey('export-close')));
      await tester.pumpAndSettle();
    });

    Future<void> pickIn(WidgetTester tester, String box, String option) async {
      final face = find.byKey(ValueKey<String>('export-$box'));
      await tester.ensureVisible(face);
      await tester.tap(face);
      await tester.pumpAndSettle();
      final row = find.ancestor(
          of: find.text(option), matching: find.byType(MenuRow));
      await tester.ensureVisible(row.last);
      await tester.tap(row.last);
      await tester.pumpAndSettle();
    }

    /// What a format can carry decides what is live: an mp4 has
    /// no alpha and only eight bits, a PNG sequence has both but no sound and
    /// no bitrate, and a WAV has no picture at all. Every one of those controls
    /// is **drawn** in each case — a control that vanished would leave the
    /// person wondering whether they had imagined it — and dead where the
    /// format cannot honour it.
    testWidgets('the format decides what is live and what is dead',
        (tester) async {
      await open(tester);

      // A dropdown's face is a HouseButton: no `onPressed` is the disabled
      // face, which is exactly what a format that cannot honour the row asks
      // for.
      bool live(String key) =>
          tester
              .widget<HouseButton>(find.descendant(
                of: find.byKey(ValueKey<String>(key)),
                matching: find.byType(HouseButton),
              ))
              .onPressed !=
          null;

      expect(live('export-audio'), isTrue);
      expect(live('export-channels'), isFalse,
          reason: 'no v1 codec in an mp4 carries alpha (docs/06 §7.4)');
      expect(live('export-depth'), isFalse, reason: 'an mp4 is eight bits');
      expect(
          tester
              .widget<SegmentOption>(
                  find.byKey(const ValueKey('export-bitrate-auto')))
              .active,
          isTrue,
          reason: 'the bitrate starts on Auto, which is the preset default');

      await pickIn(tester, 'container', 'Image sequence');
      expect(live('export-channels'), isTrue, reason: 'stills carry alpha');
      expect(live('export-depth'), isTrue, reason: 'and either depth');
      expect(live('export-audio'), isFalse,
          reason: 'a folder of stills is mute');

      await pickIn(tester, 'container', 'Sound only');
      expect(live('export-audio'), isFalse,
          reason: 'a sound file always has its sound');
      expect(live('export-audio-sample-rate'), isTrue);
      expect(live('export-channels'), isFalse,
          reason: 'a sound file has no picture to put channels in');
      expect(find.byKey(const ValueKey('export-fps')), findsOneWidget);
      expect(find.byKey(const ValueKey('export-span')), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('export-close')));
      await tester.pumpAndSettle();
    });

    testWidgets('HAP keeps an odd size and HAP Alpha turns the alpha on',
        (tester) async {
      await open(tester, before: (_, comp) {
        final was = comp.getSettings();
        comp.setSettings(
          settings: BridgeCompSettings(
            name: was.name,
            width: 1831,
            height: 1079,
            fpsNum: was.fpsNum,
            fpsDen: was.fpsDen,
            duration: was.duration,
            background: was.background,
            shutterAngle: was.shutterAngle,
            motionBlurSamples: was.motionBlurSamples,
            motionBlurLimit: was.motionBlurLimit,
          ),
        );
      });
      expect(find.textContaining('1830 × 1078'), findsWidgets);
      expect(find.text('RGB'), findsOneWidget);
      await pickIn(tester, 'container', 'MOV');
      await pickIn(tester, 'codec', 'HAP Alpha');
      expect(find.textContaining('1831 × 1079'), findsWidgets);
      expect(find.text('RGB + alpha'), findsOneWidget);
      await pickIn(tester, 'codec', 'HAP Q');
      expect(find.textContaining('1831 × 1079'), findsWidgets);
      expect(find.text('RGB'), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('export-close')));
      await tester.pumpAndSettle();
    });

    /// A spec the format cannot carry is refused *here*, in the footer, before
    /// anything is queued — and the actions go inert until it is answered. The
    /// engine refuses the same thing as a backstop; the point of asking early
    /// is that the message arrives while the fields are still on screen.
    testWidgets('a refusal stands in the footer and holds the actions',
        (tester) async {
      final target = '${Directory.systemTemp.path}/refused.mp4';
      await open(tester, picker: () async => target);
      await tester.tap(find.byKey(const ValueKey('export-choose')));
      await tester.pumpAndSettle();
      expect(
          tester
              .widget<HouseButton>(find.byKey(const ValueKey('export-start')))
              .onPressed,
          isNotNull);

      Future<void> press(Finder finder) async {
        await tester.ensureVisible(finder);
        await tester.tap(finder);
        await tester.pumpAndSettle();
      }

      await pickIn(tester, 'container', 'Image sequence');
      await press(find.byKey(const ValueKey('export-depth')));
      await press(find.text('16 bit').last);
      await pickIn(tester, 'container', 'MP4');
      expect(
          tester
              .widget<HouseButton>(find.byKey(const ValueKey('export-start')))
              .onPressed,
          isNotNull,
          reason: 'sixteen bits go back to the eight an mp4 holds');

      await pickIn(tester, 'container', 'MOV');
      await pickIn(tester, 'codec', 'ProRes 422 HQ');
      await pickIn(tester, 'container', 'MKV');
      expect(find.text('ProRes 422 HQ'), findsOneWidget,
          reason: 'a container that holds the codec keeps it');

      await press(find.byKey(const ValueKey('export-preset-save-as')));
      await tester.enterText(
          find.byKey(const ValueKey('export-preset-name')), 'YouTube');
      await press(find.byKey(const ValueKey('export-preset-save')));
      expect(find.textContaining('built-in preset'), findsOneWidget,
          reason: 'the engine says why the name is refused');
      await press(find.byKey(const ValueKey('export-preset-cancel')));

      await press(find.byKey(const ValueKey('export-also-add')));
      await pickIn(tester, 'container', 'Sound only');
      expect(
          tester
              .widget<HouseButton>(find.byKey(const ValueKey('export-start')))
              .onPressed,
          isNull,
          reason: 'nothing is queued that the file cannot carry');

      await tester.tap(find.byKey(const ValueKey('export-close')));
      await tester.pumpAndSettle();
    });

    testWidgets('a preset saves, applies and is forgotten again',
        (tester) async {
      Future<void> press(String key) async {
        final at = find.byKey(ValueKey(key));
        await tester.ensureVisible(at);
        await tester.pumpAndSettle();
        await tester.tap(at);
        await tester.pumpAndSettle();
      }

      final target = '${Directory.systemTemp.path}/kept.mp4';
      await open(tester, picker: () async => target);
      await press('export-choose');

      await press('export-preset-more');
      expect(
          tester
              .widget<MenuRow>(find.byKey(const ValueKey('export-preset-edit')))
              .enabled,
          isFalse);
      await tester.tapAt(const Offset(1, 1));
      await tester.pumpAndSettle();

      await pickIn(tester, 'container', 'Image sequence');
      await press('export-preset-save-as');
      await tester.enterText(
          find.byKey(const ValueKey('export-preset-name')), 'Test stills');
      await press('export-preset-save');

      await pickIn(tester, 'container', 'MP4');
      expect(find.text('H.264'), findsOneWidget);
      await press('export-preset');
      await tester.tap(find.text('Test stills').last);
      await tester.pumpAndSettle();
      expect(find.text('PNG'), findsOneWidget,
          reason: 'the preset carried the format it was saved with');
      expect(find.text('kept.png'), findsOneWidget,
          reason: 'and the file is named for it');

      await press('export-preset-more');
      await press('export-preset-edit');
      await press('export-preset-delete');
      expect(exportPresetList().any((p) => p.name == 'Test stills'), isFalse);

      await press('export-close');
    });

    testWidgets('a preset with no size or rate of its own takes the comp\'s',
        (tester) async {
      final comp = await open(tester);
      Future<void> tap(Finder at) async {
        await tester.ensureVisible(at);
        await tester.pumpAndSettle();
        await tester.tap(at);
        await tester.pumpAndSettle();
      }

      Future<BridgeExportSpec> saved(String name) async {
        await tap(find.byKey(const ValueKey('export-preset-save-as')));
        await tester.enterText(
            find.byKey(const ValueKey('export-preset-name')), name);
        await tap(find.byKey(const ValueKey('export-preset-save')));
        addTearDown(() => exportPresetDelete(name: name));
        return exportPresetGet(name: name, comp: comp)!;
      }

      for (final preset in ['Vertical', 'YouTube']) {
        await tap(find.byKey(const ValueKey('export-preset')));
        await tap(find.text(preset).last);
      }
      final own = await saved('Own size');
      expect((own.width, own.height, own.fps), (0, 0, 0.0));

      await tap(find.byKey(const ValueKey('export-resize')));
      expect((await saved('Resized')).width, greaterThan(0));
      for (final width in ['854', '1920']) {
        await tap(find.byKey(const ValueKey('export-resize-width')));
        await tester.enterText(
            find.descendant(
                of: find.byKey(const ValueKey('export-resize-width')),
                matching: find.byType(EditableText)),
            width);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pumpAndSettle();
      }
      final resized = await saved('Resized again');
      expect((resized.width, resized.height), (1920, 1080));

      await tap(find.byKey(const ValueKey('export-close')));
    });

    /// Every row that was drawn dead is a setting now. Changing each one and
    /// saving the result as a preset is the assertion, because a preset is the
    /// whole settings payload: what comes back out of the store is what the
    /// dialog put into the spec.
    testWidgets('the rows that were drawn dead now reach the spec',
        (tester) async {
      final comp = await open(tester);

      /// Pick an option out of a list by the words on it. The menu is drawn
      /// over the page, so the last match is the one in the menu rather than
      /// the closed face of some other row.
      Future<void> pick(String id, String option) async {
        await tester.ensureVisible(find.byKey(ValueKey<String>(id)));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(ValueKey<String>(id)));
        await tester.pumpAndSettle();
        await tester.tap(find.text(option).last);
        await tester.pumpAndSettle();
      }

      await pick('export-proxies', 'Use all proxies');
      await pick('export-guide-layers', 'Current settings');
      await pick('export-motion-blur', 'Off for all layers');
      await pick('export-retime-blend', 'Off for all layers');
      expect(find.byKey(const ValueKey('export-resample')), findsNothing);
      await tester
          .ensureVisible(find.byKey(const ValueKey('export-resize')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('export-resize')));
      await tester.pumpAndSettle();
      await pick('export-resample', 'Fast');
      expect(
          tester.getSize(find.byKey(const ValueKey('export-use-region'))).width,
          greaterThan(100));
      await pick('export-colour-space', 'Rec. 2020');
      await pick('export-audio-sample-rate', '44.100 kHz');
      await pick('export-audio-layout', 'Mono');

      await tester.ensureVisible(find.byKey(const ValueKey('export-preset-save-as')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('export-preset-save-as')));
      await tester.pumpAndSettle();
      await tester.enterText(
          find.byKey(const ValueKey('export-preset-name')), 'Live rows');
      await tester.tap(find.byKey(const ValueKey('export-preset-save')));
      await tester.pumpAndSettle();

      final stored = exportPresetGet(name: 'Live rows', comp: comp)!;
      expect(stored.useProxies, isTrue);
      expect(stored.renderGuides, isTrue);
      expect(stored.motionBlur, 2, reason: 'off for all layers is the third');
      expect(stored.retimeBlend, 1, reason: 'and the second of two');
      expect(stored.resample, isEmpty);
      expect(stored.colourSpace, 'rec2020',
          reason: 'the space crosses as its stored name, not its label');
      expect(stored.audioRate, 44100);
      expect(stored.audioChannels, 1, reason: 'one channel is the fold-down');

      exportPresetDelete(name: 'Live rows');
      await tester.tap(find.byKey(const ValueKey('export-close')));
      await tester.pumpAndSettle();
    });

    /// A layer whose Flow engine names a model this machine cannot run stops
    /// the export in the footer, because a file is a thing the user keeps and
    /// docs/08 §3.1 says an export never quietly downgrades. Preview is the
    /// half that substitutes and says so; this half refuses
    /// (docs/impl/addons.md §6.3).
    testWidgets('an export that needs an addon this machine lacks is refused',
        (tester) async {
      final target = '${Directory.systemTemp.path}/needs-an-addon.mp4';
      CompositionReference? subject;
      await open(tester, picker: () async => target, before: (state, comp) {
        subject = comp;
        final footage = state.project!.importFootage(path: 'C:/c/shot.mov');
        comp.addFootageLayer(footage: footage);
        final layer = comp.getLayers().last;
        layer.setFlowEnabled(on_: true);
        layer.setFlowParams(
          params: BridgeFlowParams(
            engine: 1,
            resolution: 0,
            detail: 1,
            smoothness: 50,
            occlusion: 0,
            fallback: 0,
            hudGuard: true,
            always: false,
          ),
        );
      });
      await tester.tap(find.byKey(const ValueKey('export-choose')));
      await tester.pumpAndSettle();

      // On a machine with the pack installed there is nothing to refuse, so
      // Export isn't pressed at all. A real export started here is still
      // winding down when the next test presses Export.
      if (subject!.addonNeeded(spec: plainSpec()) == null) {
        await tester.tap(find.byKey(const ValueKey('export-close')));
        await tester.pumpAndSettle();
        return;
      }

      await tester.tap(find.byKey(const ValueKey('export-start')));
      await tester.pumpAndSettle();

      expect(find.text(l10n.importAddonMissing),
          findsOneWidget,
          reason: 'the window says what is wrong, in the reader\'s language');
      expect(find.byKey(const ValueKey('export-check-fix-refused')), findsOneWidget,
          reason: 'and the page that mends it is one press away');
      expect(exportQueueList().where((i) => i.path == target), isEmpty,
          reason: 'nothing was queued and nothing was written');
      expect(find.text('Export queue'), findsNothing,
          reason: 'the dialogue stays up, holding what was typed into it');

      await tester.tap(find.byKey(const ValueKey('export-close')));
      await tester.pumpAndSettle();
    });

    /// Both footer actions queue the export — the difference is whether the
    /// queue runs — and the queue window opens on top, so nothing is ever
    /// started somewhere the user cannot see it.
    testWidgets('Add to queue leaves a waiting row that can be removed',
        (tester) async {
      final target = '${Directory.systemTemp.path}/queued.mp4';
      await open(tester, picker: () async => target);
      await tester.tap(find.byKey(const ValueKey('export-choose')));
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const ValueKey('export-add-to-queue')));
      await tester.pumpAndSettle();

      showExportQueueFrb(context: tester.element(find.byKey(const ValueKey('open-export'))));
      await tester.pumpAndSettle();
      final queued = exportQueueList().where((i) => i.path == target).toList();
      expect(queued, hasLength(1), reason: "the item is on the engine's list");
      expect(queued.single.state, isA<BridgeExportQueueState_Waiting>(),
          reason: 'Add to queue adds; it does not start');
      expect(queued.single.compName, 'Scene',
          reason: "the row carries the comp's name as it was at queue time");

      // And the row can be taken off again from the window. The mark comes
      // up with the pointer, so the pointer goes there first.
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(
          location: tester.getCenter(find
              .byKey(ValueKey<String>('export-queue-item-${queued.single.id}'))));
      await tester.pumpAndSettle();
      await tester.tap(find
          .byKey(ValueKey<String>('export-queue-drop-${queued.single.id}')));
      await tester.pumpAndSettle();
      await mouse.removePointer();
      expect(exportQueueList().where((i) => i.path == target), isEmpty);

      await tester.tap(find.byKey(const ValueKey('export-queue-dismiss')));
      await tester.pumpAndSettle();
    });

    /// EXPORT is the same call with the queue let loose: the item leaves
    /// Waiting the moment the window opens, and whatever the machine can
    /// actually do — encode it, or refuse for want of a GPU — the queue says
    /// so calmly and the row can be taken off again.
    ///
    /// Last in the group deliberately: it leaves the process-wide queue
    /// *running*, which is exactly what a test asserting "Add to queue does
    /// not start" must not have happen to it first.
    testWidgets('EXPORT starts the queue and reports whatever happens',
        (tester) async {
      final target = '${Directory.systemTemp.path}/exported.mp4';
      await open(tester, picker: () async => target);
      await tester.tap(find.byKey(const ValueKey('export-choose')));
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const ValueKey('export-start')));
      await tester.pumpAndSettle(const Duration(milliseconds: 400));

      final item = exportQueueList().firstWhere((i) => i.path == target);
      expect(item.state, isNot(isA<BridgeExportQueueState_Waiting>()),
          reason: 'Export lets the queue run rather than leaving it waiting');
      expect(
          item.state,
          anyOf(
            isA<BridgeExportQueueState_Running>(),
            isA<BridgeExportQueueState_Done>(),
            isA<BridgeExportQueueState_Failed>(),
          ),
          reason: 'it either runs or explains itself — never neither');

      exportQueueCancel(id: item.id);
      exportQueueRemove(id: item.id);
      await tester.pumpAndSettle();
      File(target).existsSync() ? File(target).deleteSync() : null;
    });
  }, skip: !engineAvailable);

  /// The queue's order is the order the exports run in, so it is draggable —
  /// with the application's own reorder gesture, and only for what is still
  /// waiting (the engine refuses a row that is running, has run, or has gone).
  /// The list and the move are both injected, because what is asserted here is
  /// the window's gesture rather than the engine's slot.
  group('Export queue reorder (frb)', () {
    BridgeExportQueueItem item(int id, String name,
            {UuidValue? comp, BridgeExportQueueState state =
                const BridgeExportQueueState.waiting()}) =>
        BridgeExportQueueItem(
      byScript: false,
          id: id,
          groupName: '',
          comp: comp ?? UuidValue.fromString('00000000-0000-0000-0000-000000000000'),
          compName: name,
          path: 'C:/exports/$name.mp4',
          preset: '',
          codec: 'h264',
          rangeStartFrame: -1,
          rangeEndFrame: -1,
          height: 1080,
          fps: 30,
          state: state,
          job: '',
          also: const [],
          facts: const BridgeExportFacts(
              width: 0,
              frames: 0,
              ended: 0,
              edited: false,
              missing: false,
              earlier: false,
              kept: false),
        );

    test('the export monitor follows running rows only on the Export page', () {
      final p = freshProject();
      final ui = p.uiState;
      final a = p.state.project!.newComposition(name: 'First');
      final b = p.state.project!.newComposition(name: 'Second');
      ui.setSelectedComp(b);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
      const running = BridgeExportQueueState.running(
          frame: 0, total: 40, encoder: '', paused: false);
      final first = item(1, 'First', comp: a.internalid, state: running);
      final second = item(2, 'Second', comp: b.internalid, state: running);
      ui.exportSession.observeQueue([first, item(2, 'Second', comp: b.internalid)]);
      expect(ui.selectedComp, a);
      ui.exportSession.observeQueue([second]);
      expect(ui.selectedComp, b);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
      ui.exportSession.observeQueue([first]);
      expect(ui.selectedComp, b);
    });

    testWidgets('exporting opens the Export workspace from every other',
        (tester) async {
      final p = freshProject();
      final ui = p.uiState;
      final comp = p.state.project!.newComposition(name: 'Scene');
      ui.setSelectedComp(comp);
      late BuildContext context;
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: ui,
        child: Builder(builder: (c) {
          context = c;
          return const SizedBox();
        }),
      ));
      for (final preset in [
        for (final preset in WorkspacePreset.values)
          if (preset != WorkspacePreset.export) preset,
        null,
      ]) {
        ui.workspace.applyWorkspacePreset(preset ?? WorkspacePreset.edit);
        if (preset == null) ui.workspace.activePreset = null;
        final before = panelsIn(ui.split);
        ui.maximisedPane.value = Panel.viewer.pane();
        await openExportPage(
            context: context, comp: preset == null ? null : comp);
        expect(ui.workspace.activePreset, WorkspacePreset.export);
        expect(ui.maximisedPane.value, isNull);
        expect(panelsIn(ui.split),
            containsAll([Panel.exportSettings, Panel.exportQueue]));
        ui.workspace.applyWorkspacePreset(preset ?? WorkspacePreset.edit);
        expect(panelsIn(ui.split), before, reason: '$preset as it was');
      }
      await tester.pumpAndSettle();
    });

    /// Drag one row by [dy], in steps rather than one jump: a lift needs a
    /// frame between the moves to follow the pointer, and the row is grabbed
    /// at its own centre — which is bare between the columns, and is the whole
    /// reason the row is an opaque hit target.
    Future<void> dragRow(WidgetTester tester, String key, double dy) async {
      final gesture = await tester
          .startGesture(tester.getCenter(find.byKey(ValueKey(key))));
      await tester.pump();
      for (var step = 0; step < 6; step++) {
        await gesture.moveBy(Offset(0, dy / 6));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();
    }

    /// The drag is carried at Full and marked with a line below it (docs/15
    /// §8.1). Either way the row lands where it was dropped.
    for (final level in [AnimationLevel.all, AnimationLevel.minimal]) {
      testWidgets('a waiting row is dragged to another place, at ${level.name}',
          (tester) async {
      tester.view.physicalSize = const Size(1200, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final items = [item(1, 'One'), item(2, 'Two'), item(3, 'Three')];
      final moves = <(int, int)>[];
      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        animationLevel: level,
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('open-queue'),
            onPressed: () => showExportQueueFrb(
              context: context,
              list: () => List.of(items),
              move: ({required int id, required int index}) {
                moves.add((id, index));
                final row = items.removeAt(items.indexWhere((i) => i.id == id));
                items.insert(index.clamp(0, items.length), row);
              },
            ),
            child: const Text('Open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1200, 900),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('open-queue')));
      await tester.pumpAndSettle();

      if (level != AnimationLevel.all) {
        final held = await tester.startGesture(tester
            .getCenter(find.byKey(const ValueKey('export-queue-item-3'))));
        await tester.pump();
        for (var step = 0; step < 6; step++) {
          await held.moveBy(const Offset(0, -2 * exportQueueRow / 6));
          await tester.pump();
        }
        final line = find.byKey(const ValueKey('export-queue-drop-line'));
        expect(line, findsOneWidget);
        expect(
            find.descendant(
                of: line,
                matching: find.byKey(const ValueKey('export-queue-item-1'))),
            findsOneWidget,
            reason: 'on the row it is aimed at');
        final border =
            (tester.widget<DecoratedBox>(line).decoration as BoxDecoration)
                .border! as Border;
        expect(border.top.width, 2, reason: 'over it: the row came from below');
        expect(border.bottom, BorderSide.none);
        expect(moves, isEmpty, reason: 'nothing moves until the drop');
        await held.cancel();
        await tester.pump();
        expect(line, findsNothing);
      }

      // The last row, dragged up onto the first. In steps, because a drag
      // reported as one jump is consumed starting the gesture and lands the
      // avatar back where it began.
      await dragRow(tester, 'export-queue-item-3', -2 * exportQueueRow);

      expect(moves, [(3, 0)],
          reason: 'the row that was dragged, and the place it was dropped on');
      expect(items.map((i) => i.id), [3, 1, 2],
          reason: 'and the list came back in the new order');

      await tester.tap(find.byKey(const ValueKey('export-queue-dismiss')));
      await tester.pumpAndSettle();
    });
    }

  }, skip: !engineAvailable);

  /// The welcome screen is the window when Lumit opens: the shell must not be
  /// in the tree behind it, or the first-run question would open underneath a
  /// screen nothing can be clicked through.
  group('The welcome screen', () {
    testWidgets('is the whole window, and hands over to the shell',
        (tester) async {
      tester.view.physicalSize = const Size(1800, 1100);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        child: const Stack(children: [BootGate()]),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreenFrb), findsOneWidget);
      expect(find.byKey(const ValueKey('welcome-card-new')).hitTestable(),
          findsOneWidget);
      expect(find.byType(LumitAppView), findsNothing,
          reason: 'and the shell is not behind it');

      await tester.runAsync(() => p.state.openProject('/nowhere/none.lum'));
      await tester.pump(const Duration(seconds: 1));
      final said = tester
          .widget<Text>(find.byKey(const ValueKey('notice-message')))
          .data!;
      expect(said.replaceAll('\n', ''),
          l10n.couldNotOpen('/nowhere/none.lum'));

      await tester.tap(find.byKey(const ValueKey('welcome-card-new')));
      await tester.pumpAndSettle();
      expect(find.byType(LumitAppView), findsOneWidget);
    });

  }, skip: !engineAvailable);
}
