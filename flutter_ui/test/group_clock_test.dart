import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/group_clock.dart';

void main() {
  test('a move between two parts of a frame at 29.97 stays exact', () {
    BridgeRational own(double frames) => BridgeRational(
        num: (frames * 1000000).round() * 1001, den: 1000000 * 30000);
    final by = timeLess(own(912.333333), own(900.666666));
    expect(by.den, greaterThan(0));
    expect(by.num / by.den, closeTo(11.666667 * 1001 / 30000, 1e-9));
  });
}
