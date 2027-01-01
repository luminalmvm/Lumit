import 'dart:async';
import 'dart:ui' show AppExitResponse;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/background.dart';

void main() {
  testWidgets('a Mac is told while a question about quitting waits',
      (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    const channel = MethodChannel('lumit/window');
    final said = <Object?>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel,
        (call) async {
      if (call.method == 'quitQuestion') said.add(call.arguments);
      return null;
    });
    for (final answer in AppExitResponse.values) {
      said.clear();
      final question = Completer<AppExitResponse>();
      final quitting =
          answerQuit(() => question.future).then((answer) => said.add(answer));
      await tester.pump();
      expect(said, [true]);
      question.complete(answer);
      await quitting;
      await tester.pump(const Duration(milliseconds: 1));
      expect(
          said,
          answer == AppExitResponse.exit
              ? [true, false, answer]
              : [true, answer, false]);
    }
    debugDefaultTargetPlatformOverride = null;
  });
}
