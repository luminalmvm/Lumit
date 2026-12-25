import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/secret_store.dart';

void main() {
  test('a secret in a file is private before it is written', () async {
    final home = Directory.systemTemp.createTempSync('lumit-secret-');
    addTearDown(() => home.deleteSync(recursive: true));
    final file = File('${home.path}/secrets/token');

    expect(await writePrivateFile(file, 'long', chmod: 'false'), isFalse);
    expect(file.existsSync(), isFalse);

    expect(await writePrivateFile(file, 'long'), isTrue);
    expect(file.readAsStringSync(), 'long');
    expect(file.statSync().mode & 0x1ff, 0x180);
    expect(file.parent.statSync().mode & 0x1ff, 0x1c0);

    Process.runSync('chmod', ['644', file.path]);
    expect(await writePrivateFile(file, 'next'), isTrue);
    expect(file.readAsStringSync(), 'next');
    expect(file.statSync().mode & 0x1ff, 0x180);
  }, skip: Platform.isWindows ? 'Windows keeps secrets elsewhere' : false);
}
