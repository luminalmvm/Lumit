
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/track_surface.dart';

void main() {
  const leaning = [
    Offset(120, 60),
    Offset(300, 90),
    Offset(280, 210),
    Offset(110, 240),
  ];

  bool open(List<Offset> q) => [
        for (var i = 0; i < 4; i++)
          (q[(i + 1) % 4] - q[i], q[(i + 2) % 4] - q[(i + 1) % 4])
      ].every((s) => s.$1.dx * s.$2.dy - s.$1.dy * s.$2.dx > 0);

  test('a corner goes where it is put, and slides rather than fold', () {
    const free = Offset(310, 260);
    expect(withCorner(leaning, 2, free, 4)[2], free);
    for (var corner = 0; corner < 4; corner++) {
      for (var x = -200.0; x < 600; x += 37) {
        for (var y = -200.0; y < 600; y += 41) {
          final bent = withCorner(leaning, corner, Offset(x, y), 4);
          expect(open(bent), isTrue, reason: '$corner $x $y');
          for (var i = 0; i < 4; i++) {
            if (i != corner) expect(bent[i], leaning[i]);
          }
        }
      }
    }
  });

  test('the grid meets the corners and leans with them', () {
    final at = across(leaning);
    for (final (i, (u, v)) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .indexed) {
      expect((at(u, v) - leaning[i]).distance, lessThan(1e-6));
    }
    final middle = at(0.5, 0.5);
    double off(Offset a, Offset b) =>
        ((b - a).dx * (middle - a).dy - (b - a).dy * (middle - a).dx).abs() /
        (b - a).distance;
    expect(off(leaning[0], leaning[2]), lessThan(1e-6));
    expect(off(leaning[1], leaning[3]), lessThan(1e-6));
  });
}
