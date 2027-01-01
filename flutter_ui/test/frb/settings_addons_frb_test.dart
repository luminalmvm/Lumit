// Settings → Addons: the page the optional downloads live on.
//
// What the *service* does with a catalogue, a download and a digest is
// `test/addons_test.dart`, which fakes every seam and never touches an engine.
// This file asserts the other half: that the page is in the sidebar, and that
// its list is drawn from what the engine makes of a catalogue.
//
// Opening the page fetches the catalogue, which a test can't: the test binding
// answers every request with a refusal. So the list here is a kept one, put
// where the page keeps it.

import 'dart:convert';
import 'dart:io' show Directory, File, Platform, Process;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart' show LumitUiState;
import 'package:lumit_flutter/shell/settings_addons.dart' show AddonRow;
import 'package:lumit_flutter/shell/settings_window_frb.dart';
import 'package:lumit_flutter/src/rust/api/addons.dart' show addonsDir;
import 'package:lumit_flutter/src/rust/api/blender.dart' show chooseBlender;
import 'package:lumit_flutter/state/addons.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

Map<String, Object?> _entry(String id, String name,
        [Map<String, Object?>? model]) =>
    {
      'format': 1,
      'id': id,
      'kind': model == null ? 'runtime' : 'model',
      'name': name,
      'version': '1.0',
      'licence': 'Apache-2.0 AND MIT',
      'size': 7,
      'requires': [if (model != null) 'runtime'],
      'platforms': {
        'any': {
          'downloads': [
            {
              'url': 'https://example.invalid/$id.onnx',
              'sha256': '0' * 64,
              'size': 7,
              'unpack': 'file',
              'dest': '$id.onnx',
            }
          ],
        },
      },
      if (model != null) 'model': model,
    };

/// A list as the page keeps it.
void keep() {
  final kept = File('${addonsDir()}/.catalogue.json')
    ..createSync(recursive: true)
    ..writeAsStringSync(jsonEncode({
      'format': 1,
      'addons': [
        _entry('runtime', 'ONNX Runtime'),
        _entry('rife', 'RIFE 4.9', {
          'task': 'synthesis',
          'arch': 'rife',
          'file': 'rife.onnx',
          'img0': 'img0',
          'img1': 'img1',
          'timestep': 'timestep',
          'output': 'output',
          'multiple': 32,
        }),
        _entry('sam2-hiera-tiny', 'SAM 2.1 Hiera Tiny', {
          'task': 'segmentation',
          'arch': 'sam2',
          'encoder': 'encoder.onnx',
          'decoder': 'decoder.onnx',
          'image': 'image',
          'embed': 'image_embed',
          'high_res': ['high_res_feats_0', 'high_res_feats_1'],
          'point_coords': 'point_coords',
          'point_labels': 'point_labels',
          'mask_input': 'mask_input',
          'has_mask_input': 'has_mask_input',
          'masks': 'masks',
          'iou': 'iou_predictions',
          'size': 1024,
          'mean': [0.485, 0.456, 0.406],
          'std': [0.229, 0.224, 0.225],
        }),
        _entry('gigaam-v4', 'GigaAM v4', {'task': 'speech', 'arch': 'giga-am'}),
        _entry('cohere-transcribe-2', 'Cohere Transcribe 2.0', {
          'task': 'speech',
          'arch': 'cohere',
          'nano': false,
          'weights': 'q4',
        }),
        _entry('nemotron-align-v2', 'Nemotron Word Alignment',
            {'task': 'alignment', 'arch': 'nemotron'}),
      ],
    }));
  addTearDown(kept.deleteSync);
}

/// Let the refused request come back.
Future<void> answered(WidgetTester tester) async {
  await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 100)));
  await tester.pumpAndSettle();
}

void main() {
  setUpAll(initEngineForTests);

  group('Settings → Addons (frb)', () {
    Future<LumitUiState> open(WidgetTester tester,
        {bool straightThere = false}) async {
      tester.view.physicalSize = const Size(1200, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('open-settings'),
            onPressed: () => showSettingsWindowFrb(
              context,
              initialPage:
                  straightThere ? SettingsPage.addons : SettingsPage.general,
            ),
            child: const Text('Open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1200, 900),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('open-settings')));
      await tester.pumpAndSettle();
      if (!straightThere) {
        await tester.tap(find.byKey(const ValueKey('settings-page-addons')));
        await tester.pumpAndSettle();
      }
      return p.uiState;
    }

    testWidgets('the engine is read on entry, not on every rebuild',
        (tester) async {
      final ui = await open(tester);
      final service = ui.addons;

      expect(service.folder, isNotNull);
      expect(service.entries, isEmpty);
      await answered(tester);
      expect(service.listFailure, AddonFailure.network);
      if (service.packs.isEmpty) {
        expect(find.text('Lumit could not reach the list.'), findsOneWidget);
        expect(find.byKey(const ValueKey('settings-addons-again')),
            findsOneWidget);
      }
    });

    testWidgets('an addon is found by its group, its other names and languages',
        (tester) async {
      keep();
      await open(tester, straightThere: true);
      await answered(tester);
      expect(find.textContaining('List from'), findsOneWidget);
      Future<Set<String>> search(String words) async {
        await tester.enterText(
            find.byKey(const ValueKey('settings-search')), words);
        await tester.pumpAndSettle();
        return {
          for (final row in tester.widgetList<AddonRow>(find.byType(AddonRow)))
            row.addon.id
        };
      }

      expect(await search('rotoscoping'), {'sam2-hiera-tiny'});
      expect(await search('Roto brush'), {'sam2-hiera-tiny'});
      expect(await search('Russian'), containsAll(<String>['gigaam-v4']));
      expect(await search('RIFE'), {'rife'});
    });

    testWidgets('the Blender line holds until the next answer lands',
        (tester) async {
      final made = Directory.systemTemp.createTempSync('lumit-blender');
      final program = File('${made.path}/blender')
        ..writeAsStringSync('#!/bin/sh\necho "Blender 9.8.7"\n');
      Process.runSync('chmod', ['+x', program.path]);
      addTearDown(() {
        chooseBlender(path: '');
        made.deleteSync(recursive: true);
      });
      final ui = await open(tester);
      ui.workspace.setBlenderPath(program.path);
      chooseBlender(path: program.path);
      await tester.tap(find.byKey(const ValueKey('settings-page-general')));
      await tester.pump();
      await tester.enterText(
          find.byKey(const ValueKey('settings-search')), l10n.settingsBlender);
      final line = find.textContaining('9.8.7');
      await settleFrb(tester, until: () => line.evaluate().isNotEmpty);
      expect(line, findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('settings-blender-clear')));
      await tester.pump();
      expect(line, findsOneWidget);
      await settleFrb(tester);
    }, skip: Platform.isWindows);

    testWidgets('plugins that never answered can be asked again',
        (tester) async {
      final service = (await open(tester)).extensions;
      final again = find.byKey(const ValueKey('settings-plugins-scan-again'));
      await tester.scrollUntilVisible(again, 200,
          scrollable: find.byType(Scrollable).last);
      expect(tester.widget<HouseButton>(again).onPressed, isNotNull);

      service
        ..silentPlugins = 2
        ..scanningPlugins = true;
      await tester.runAsync(service.refresh);
      await tester.pumpAndSettle();
      expect(find.text("2 plugin files aren't answering"), findsOneWidget);
      expect(tester.widget<HouseButton>(again).onPressed, isNull,
          reason: 'one scan at a time');
    });
  });
}
