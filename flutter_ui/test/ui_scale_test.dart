// UI scale (Settings → Interface → UI scale): the [UiScaleView] wrapper
// scales layout AND hit-testing together — the mechanism recorded in
// widgets/ui_scale.dart and docs/archive/flutter-port/05.
//
// A presentation baseline of ×1.1 sits underneath the user's own factor:
// the size the owner tested at 110% is what the shipped 100% now draws. So the
// factor the view is *given* is the user's, and what it *draws* is that over
// the baseline — which is what these expectations are written against.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/widgets/ui_scale.dart';

void main() {
  testWidgets('at 2× the user factor the child lays out at the drawn size',
      (tester) async {
    await tester.binding.setSurfaceSize(const Size(880, 660));
    final key = GlobalKey();
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: UiScaleView(
        scale: 2.0,
        child: SizedBox.expand(key: key),
      ),
    ));

    final size = tester.getSize(find.byKey(key));
    expect(size.width, closeTo(880 / 2.2, 0.01));
    expect(size.height, closeTo(660 / 2.2, 0.01));

    final rect = tester.getRect(find.byKey(key));
    expect(rect.width, closeTo(880, 0.01));
    expect(rect.height, closeTo(660, 0.01));
  });
}
