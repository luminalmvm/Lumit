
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
  });

  test('a typed time reads its digits from the frames up', () {
    int? at(String text) => frameOfTypedTime(text, 30, 1);
    expect(at('20'), 20);
    expect(at('2000'), 20 * 30);
    expect(at('30829'), (3 * 60 + 8) * 30 + 29);
    expect(at('01020304'), (3600 + 2 * 60 + 3) * 30 + 4);
    for (final dot in ['.', ',', ';', ':', '/', r'\', '|']) {
      expect(at('${dot}200'), 200, reason: dot);
      expect(at('300$dot'), 300 * 30, reason: dot);
      expect(at('5${dot}12'), 5 * 30 + 12, reason: dot);
    }
    expect(at('00:01:02:03'), 62 * 30 + 3);
    for (final not in ['', '.', 'abc', '-20', '1:2:3:4:5']) {
      expect(at(not), isNull, reason: not);
    }
  });
}
