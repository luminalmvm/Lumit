import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/file_dialogs.dart';

void main() {
  testWidgets('a project name typed without .lum asks before replacing one',
      (tester) async {
    final folder = Directory.systemTemp.createTempSync('lumit-save');
    addTearDown(() => folder.deleteSync(recursive: true));
    final typed = '${folder.path}/Night v1.2';
    File('$typed.lum').createSync();
    final offered = <String>[];
    final answers = <String?>[typed, null, '$typed b'];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('plugins.flutter.io/file_selector'), (call) async {
      offered.add((call.arguments as Map)['suggestedName'] as String);
      return answers.removeAt(0);
    });

    expect(await pickProjectSaveLocation(), isNull);
    expect(offered, ['untitled.lum', 'Night v1.2.lum']);
    expect(await pickProjectSaveLocation(), '$typed b.lum');
  });
}
