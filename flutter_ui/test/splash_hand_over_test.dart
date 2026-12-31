import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/splash_window.dart';

void main() {
  testWidgets('a splash still opening when the main window is ready is dropped',
      (tester) async {
    final calls = <String>[];
    Future<void>? closing;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('lumit/window'), (call) async {
      calls.add(call.method);
      if (call.method == 'splashScale') return 1.0;
      if (call.method == 'splash') {
        closing = BootSplash.handOver();
        return true;
      }
      return null;
    });

    await tester.runAsync(() async {
      expect(await BootSplash.open(version: '1', step: ''), isNull);
      await closing;
      await Future<void>.delayed(const Duration(milliseconds: 120));
      expect(calls, ['splashScale', 'splash', 'splashClose']);

      calls.clear();
      expect(await BootSplash.open(version: '1', step: ''), isNull);
      expect(calls, ['splashScale']);
    });
  });
}
