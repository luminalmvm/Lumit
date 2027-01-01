import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/preset_library.dart';
import 'package:lumit_flutter/panels/preset_save.dart';
import 'package:lumit_flutter/state/workspace.dart';

void main() {
  test('a renamed preset takes its picture with it', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final folder = Directory.systemTemp.createTempSync('lumit-preset');
    addTearDown(() => folder.deleteSync(recursive: true));
    File at(String name) => File('${folder.path}/$name');
    at('Smoke 1.2.lumfx').writeAsStringSync('{"name": "Smoke 1.2"}');
    at('Smoke 1.2.jpg').writeAsStringSync('picture');
    expect(
        await renamePresetFile(
            Workspace(), at('Smoke 1.2.lumfx').path, at('Fog.lumfx').path,
            from: 'Smoke 1.2', to: 'Fog'),
        isTrue);
    expect(at('Fog.jpg').existsSync(), isTrue);
    expect(at('Smoke 1.2.jpg').existsSync(), isFalse);
  });

  test('renamed nodes keep their own star and place in Recent', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final folder = Directory.systemTemp.createTempSync('lumit-nodes');
    addTearDown(() => folder.deleteSync(recursive: true));
    final file = File('${folder.path}/Glow.lumgrp')
      ..writeAsStringSync('{"name": "Glow"}');
    final ws = Workspace()
      ..favouriteEffects.addAll({'node:Glow', 'preset:Glow'})
      ..presetBrowser['recent'] = ['node:Glow'];
    expect(
        await renamePresetFile(ws, file.path, '${folder.path}/Halo.lumgrp',
            from: 'Glow', to: 'Halo'),
        isTrue);
    expect(ws.favouriteEffects, {'node:Halo', 'preset:Glow'});
    expect(ws.recentPresets, ['node:Halo']);
  });
}
