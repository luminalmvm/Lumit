
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/timecode.dart';

void main() {
  test('a signed timecode round-trips at an inexact rate', () {
    for (final frame in [0, 1, 29, 30, 899, -1, -30, -1801]) {
      final shown = timecodeOfRateSigned(frame, 30000, 1001);
      expect(framesOfTimecodeSigned(shown, 30000, 1001), frame,
          reason: 'frame $frame reads back from $shown');
    }
    // Drop-frame skips two numbers a minute, so an hour of 29.97 is 107892
    // frames and the first frame of the second minute is numbered 02.
    expect(timecodeOfRate(107892, 30000, 1001, dropFrame: true), '01:00:00;00');
    expect(timecodeOfRate(1800, 30000, 1001, dropFrame: true), '00:01:00;02');
    expect(framesOfTimecode('01:00:00;00', 30000, 1001), 107892);
    expect(framesOfTimecode('00:01:00;04', 60000, 1001), 3600);
    expect(framesOfTimecode('00:01:00;03', 60000, 1001), isNull);
  });

  test('a 60 fps recording with a slightly faster average reads as 60 fps', () {
    const n = 60000001;
    const d = 1000000;
    expect(timecodeOfRate(3599, n, d), '00:00:59:59');
    expect(timecodeOfRate(3600, n, d), '00:01:00:00');
    expect(framesOfTimecode('05:14:59:59', n, d), 1133999);
  });
}
