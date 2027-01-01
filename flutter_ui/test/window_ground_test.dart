import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/window_backdrop.dart';

void main() {
  testWidgets('the runner hears the theme\'s ground once for each colour',
      (tester) async {
    final sent = <int>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('lumit/window'), (call) async {
      if (call.method == 'ground') {
        sent.add((call.arguments as Map)['colour'] as int);
      }
      return null;
    });
    const night = Color(0xff08090b), day = Color(0xffeef0f2);
    for (final colour in [night, night, day, day, night]) {
      WindowBackdrop.ground(colour);
    }
    await tester.pump();
    expect(sent,
        Platform.isWindows ? [0xff08090b, 0xffeef0f2, 0xff08090b] : isEmpty);
  });
}
