import 'dart:io';
import 'dart:ui';

import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

Future<void> _sway(String command) async {
  final result = await Process.run('swaymsg', [command]);
  if (result.exitCode == 0) return;
  stderr.writeln('$command: ${result.stdout}${result.stderr}');
  exit(1);
}

Future<bool> _keepsTo(int rate) async {
  await Future<void>.delayed(const Duration(seconds: 1));
  final starts = <int>[];
  void add(List<FrameTiming> timings) => starts.addAll([
        for (final timing in timings)
          timing.timestampInMicroseconds(FramePhase.vsyncStart)
      ]);
  SchedulerBinding.instance.addTimingsCallback(add);
  await Future<void>.delayed(const Duration(seconds: 3));
  SchedulerBinding.instance.removeTimingsCallback(add);
  final gaps = [
    for (var i = 1; i < starts.length; i++) starts[i] - starts[i - 1]
  ]..sort();
  final usual = gaps.isEmpty ? 0 : gaps[gaps.length ~/ 2];
  stdout.writeln('$rate Hz: ${gaps.length} frames, usually $usual us apart');
  return (usual - 1000000 / rate).abs() < 2000;
}

Future<void> main() async {
  runApp(Directionality(
    textDirection: TextDirection.ltr,
    child: TweenAnimationBuilder(
      tween: Tween(begin: 0.0, end: 600.0),
      duration: const Duration(minutes: 2),
      builder: (_, angle, child) =>
          Transform.rotate(angle: angle, child: child),
      child: const Center(child: Text('Lumit')),
    ),
  ));
  await _sway('output HEADLESS-1 mode --custom 640x480@125Hz');
  var right = await _keepsTo(125);
  await _sway('output HEADLESS-1 mode --custom 640x480@60Hz');
  right = await _keepsTo(60) && right;
  await _sway('create_output');
  await _sway('output HEADLESS-2 mode --custom 640x480@125Hz');
  await _sway('move container to output HEADLESS-2');
  right = await _keepsTo(125) && right;
  exit(right ? 0 : 1);
}
