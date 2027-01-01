// ignore_for_file: implementation_imports, invalid_use_of_internal_member

import 'package:flutter/scheduler.dart';
import 'package:flutter/src/foundation/_features.dart' show isWindowingEnabled;
import 'package:flutter/src/widgets/_window.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/pop_out.dart';

class _Window extends Fake implements RegularWindowController {
  _Window(this.shut);
  final List<SchedulerPhase> shut;

  @override
  void destroy() => shut.add(SchedulerBinding.instance.schedulerPhase);
}

class _Owner extends Fake implements WindowingOwner {
  final shut = <SchedulerPhase>[];

  @override
  RegularWindowController createRegularWindowController({
    required RegularWindowControllerDelegate delegate,
    Size? size,
    BoxConstraints? constraints,
    required bool resizable,
    String? title,
  }) =>
      _Window(shut);
}

void main() {
  testWidgets('windows closed from a frame shut once it is over',
      (tester) async {
    isWindowingEnabled = true;
    addTearDown(() => isWindowingEnabled = false);
    final owner = _Owner();
    tester.binding.windowingOwner = owner;
    for (var i = 0; i < 3; i++) {
      final window = PopOutWindow.open(
          title: '', size: const Size(300, 200), onClosed: () {})!;
      tester.binding.addPostFrameCallback((_) => window.close());
    }
    tester.binding.scheduleFrame();
    await tester.pump();
    await tester.pump(Duration.zero);
    expect(owner.shut, List.filled(3, SchedulerPhase.idle));
  });
}
