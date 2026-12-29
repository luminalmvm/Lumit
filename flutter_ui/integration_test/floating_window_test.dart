// ignore_for_file: implementation_imports, invalid_use_of_internal_member

import 'dart:ui' show PlatformDispatcher;

import 'package:flutter/src/widgets/_window.dart'
    show createDefaultWindowingOwner;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:lumit_flutter/shell/pop_out.dart';

Widget _page(String text, [PopOutWindow? out]) => Directionality(
      textDirection: TextDirection.ltr,
      child: ViewAnchor(
        view: out?.view(const Directionality(
            textDirection: TextDirection.ltr, child: Text('out'))),
        child: Text(text),
      ),
    );

class _RealEngine extends TestPlatformDispatcher {
  _RealEngine() : super(platformDispatcher: PlatformDispatcher.instance);

  @override
  int? get engineId => PlatformDispatcher.instance.engineId;
}

class _Binding extends IntegrationTestWidgetsFlutterBinding {
  late final _engine = _RealEngine();

  @override
  TestPlatformDispatcher get platformDispatcher => _engine;
}

void main() {
  enablePopOut();
  final binding = _Binding();
  binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
  binding.windowingOwner = createDefaultWindowingOwner();

  testWidgets('two windows open beside the main one, and close', (tester) async {
    await tester.pumpWidget(_page('main'));

    PopOutWindow open(String title) => PopOutWindow.open(
        title: title, size: const Size(420, 300), onClosed: () {})!;
    final first = open('First');
    final second = open('Second');
    expect({first.viewId, second.viewId, tester.view.viewId}, hasLength(3));

    await tester.pumpWidget(_page('main', first));
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('out'), findsOneWidget);
    expect(find.text('main'), findsOneWidget);

    await NativeWindows.adopt(first.handle, ownTitle: false, onTop: false);
    final frame = await NativeWindows.frame(first.handle);
    expect(frame?.bounds.size.isEmpty, isFalse);

    await tester.pumpWidget(_page('main'));
    first.close();
    second.close();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('main'), findsOneWidget);
    expect(find.text('out'), findsNothing);
  });
}
