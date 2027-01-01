import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/shell/pop_out.dart';

final _open = ValueNotifier<List<PopOutWindow>>([]);

Widget _page(String text) => Directionality(
      textDirection: TextDirection.ltr,
      child: TweenAnimationBuilder(
        tween: Tween(begin: 0.0, end: 600.0),
        duration: const Duration(minutes: 2),
        builder: (_, angle, child) =>
            Transform.rotate(angle: angle, child: child),
        child: Center(child: Text(text)),
      ),
    );

Future<void> main() async {
  enablePopOut();
  runApp(ValueListenableBuilder(
    valueListenable: _open,
    builder: (_, windows, child) => ViewAnchor(
      view: ViewCollection(
          views: [for (final window in windows) window.view(_page('out'))]),
      child: child!,
    ),
    child: _page('main'),
  ));
  for (var round = 0; round < 8; round++) {
    final windows = [
      for (final title in ['First', 'Second'])
        PopOutWindow.open(
            title: title, size: const Size(420, 300), onClosed: () {})!,
    ];
    _open.value = windows;
    await Future<void>.delayed(const Duration(seconds: 1));
    for (final window in windows) {
      await NativeWindows.adopt(window.handle, ownTitle: false, onTop: false);
      final frame = await NativeWindows.frame(window.handle);
      if (frame!.bounds.isEmpty) exit(1);
    }
    for (final window in windows) {
      _open.value = [..._open.value]..remove(window);
      window.close();
      await Future<void>.delayed(const Duration(milliseconds: 300));
    }
  }
  exit(0);
}
