import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_compare.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  testWidgets('a compare line keeps up with several moves in one frame',
      (tester) async {
    var at = 0.5;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Builder(
          builder: (context) => viewerCompareSeam(context,
              LumitTheme.dark(), 800, 400, (value) => at = value),
        ),
      ),
    ));
    final drag = await tester.startGesture(const Offset(400, 300));
    await drag.moveBy(const Offset(40, 0));
    final from = at;
    await drag.moveBy(const Offset(40, 0));
    await drag.moveBy(const Offset(40, 0));
    expect(at - from, closeTo(0.1, 0.001));
    await drag.up();
    await tester.pump(const Duration(milliseconds: 50));
  });
}
