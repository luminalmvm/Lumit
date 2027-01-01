@Tags(['opens-project'])
library;

import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:archive/archive.dart';
import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/viewer_view_cube.dart';
import 'package:lumit_flutter/shell/app_shell.dart';
import 'package:lumit_flutter/src/rust/api/addons.dart';
import 'package:lumit_flutter/src/rust/api/blender.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/addons.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/theme/theme.dart';

import 'frb_test_support.dart';

const _program = r'''
#!/bin/sh
for out; do :; done
here=$(dirname "$0")
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  [ -e "$here/go" ] && cp "$here/model.glb" "$out" && exit 0
  sleep 0.5
done
exit 1
''';

Uint8List _triangle() {
  const json = '{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],'
      '"nodes":[{"mesh":0}],'
      '"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],'
      '"accessors":[{"bufferView":0,"componentType":5126,"count":3,'
      '"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],'
      '"bufferViews":[{"buffer":0,"byteLength":36}],'
      '"buffers":[{"byteLength":36}]}';
  final text = utf8.encode(json.padRight((json.length + 3) & ~3));
  Uint8List words(List<int> of) => Uint32List.fromList(of).buffer.asUint8List();
  return Uint8List.fromList([
    ...ascii.encode('glTF'),
    ...words([2, 12 + 8 + text.length + 8 + 36, text.length]),
    ...ascii.encode('JSON'),
    ...text,
    ...words([36]),
    ...ascii.encode('BIN'), 0,
    ...Float32List.fromList([0, 0, 0, 1, 0, 0, 0, 1, 0]).buffer.asUint8List(),
  ]);
}

File _addon(Directory into) {
  final model = _triangle();
  final packed = Uint8List.fromList(ZipEncoder().encode(Archive()
    ..addFile(ArchiveFile.string('app/run', _program.trimLeft())..mode = 0x1ed)
    ..addFile(ArchiveFile('app/model.glb', model.length, model))));
  final entry = ByteData.sublistView(packed);
  for (var at = 0; at < packed.length - 5; at++) {
    if (entry.getUint32(at) == 0x504b0102) packed[at + 5] = 3;
  }
  File('${into.path}/app.zip').writeAsBytesSync(packed);
  return File('${into.path}/addon.json')
    ..writeAsStringSync(jsonEncode({
      'format': 2, 'id': blendAddonId, 'kind': 'program', 'name': 'Test',
      'version': '1', 'size': packed.length, 'licence': 'MIT',
      'platforms': {
        'any': {
          'runs': 'app/run', 'installed_bytes': 9,
          'downloads': [
            {
              'url': 'https://example.invalid/app.zip', 'unpack': 'folder',
              'sha256': '${sha256.convert(packed)}', 'size': packed.length,
            },
          ],
        },
      },
    }));
}

void main() {
  setUpAll(() async {
    await initEngineForTests();
    final font = File('assets/fonts/HankenGrotesk-Regular.otf').readAsBytesSync();
    await (FontLoader('Hanken Grotesk')
          ..addFont(Future.value(ByteData.sublistView(font))))
        .load();
  });

  for (final from in [WorkspacePreset.edit, WorkspacePreset.export]) {
    testWidgets('an install shows by itself in ${from.name}', (tester) async {
      chooseBlender(path: '');
      if (Platform.isWindows || await tester.runAsync(findBlender) != null) {
        markTestSkipped('a pretend program needs a shell and no real one');
        return;
      }
      final made = Directory.systemTemp.createTempSync('blend-addon');
      addTearDown(() => made.deleteSync(recursive: true));
      addTearDown(() {
        final left = Directory('${addonsDir()}/$blendAddonId');
        if (left.existsSync()) addonRemove(id: blendAddonId);
      });
      final addon = _addon(made);
      final blend = File('${made.path}/a.blend')
        ..writeAsStringSync('BLENDER-v502');

      final before = exportDefaultsGet();
      addTearDown(() => exportDefaultsSet(defaults: before));
      exportDefaultsSet(
          defaults: BridgeExportDefaults(
              preset: '', changed: false, filenameTemplate: '{comp}',
              destination: 'folder', folder: made.path));

      final p = freshProject();
      final u = p.uiState;
      u.workspace.setAnimationLevel(AnimationLevel.none);
      final comp = p.state.project!.newComposition(name: 'Scene');
      u.setSelectedComp(comp);
      tester.view.physicalSize = const Size(1600, 1000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(LumitAppNew(p.state, u, welcome: false));
      await settleFrb(tester);

      Finder key(String start) => find.byWidgetPredicate((w) =>
          w.key is ValueKey && '${(w.key! as ValueKey).value}'.startsWith(start));
      bool says(String what) =>
          find.byWidgetPredicate((w) => w is ViewLookTag && w.look == what)
              .evaluate().isNotEmpty;
      final refusal = find.text(l10n.exportAddonMissing);
      Future<void> until(String what, bool Function() done) async {
        for (var i = 0; i < 60 && !done(); i++) {
          await settleFrb(tester, slice: const Duration(milliseconds: 40));
          await tester.pump(const Duration(milliseconds: 500));
        }
        expect(done(), isTrue, reason: what);
      }

      await tester.runAsync(() => pickedFiles(paths: [blend.path]));
      comp.addFootageLayer(
          footage: p.state.project!.importFootage(path: blend.path));
      p.state.notifyDocumentChanged();
      await until('the Viewer asks', () => says(l10n.projectItemNeedsAddon));
      expect(key('needs-addon-'), findsOneWidget);
      if (from == WorkspacePreset.export) {
        u.workspace.applyWorkspacePreset(from);
        await settleFrb(tester);
        await tester.tap(key('export-add-to-queue'));
        await until('refused', () => refusal.evaluate().isNotEmpty);
        await tester.tap(key('export-check-fix-refused'));
      } else {
        await tester.tap(key('needs-addon-'));
      }
      await until('Settings', () => key('settings-').evaluate().isNotEmpty);

      await tester.runAsync(() => u.addons.installFromFile(addon.path));
      expect(u.addons.failure, isNull);
      await until('converting', () => says(l10n.projectItemConverting));
      expect(refusal, findsNothing);
      expect(key('needs-addon-'), findsNothing);
      expect(key('converting-').evaluate().length,
          from == WorkspacePreset.edit ? 1 : 0);

      File('${addonsDir()}/$blendAddonId/app/go').createSync();
      await until('drawn', () => says(''));
      expect(key('converting-'), findsNothing);
      expect(key('settings-'), findsWidgets);
      expect(comp.unreadModels(), isEmpty);

      u.addons.remove(blendAddonId);
      u.workspace.applyWorkspacePreset(WorkspacePreset.edit);
      await settleFrb(tester);
      await until(
          'still drawn',
          () =>
              says('') &&
              !u.model.layers.any((l) =>
                  l.info.kind == BridgeLayerKind.model &&
                  l.info.modelRows == null));
      await tester.pump(const Duration(milliseconds: 300));
      expect(key('needs-addon-'), findsNothing);
      expect(key('blender-failed-'), findsNothing);
      await tester.pumpWidget(const SizedBox());
      await settleFrb(tester);
    });
  }
}
