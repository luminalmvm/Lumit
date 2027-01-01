import 'package:flutter/rendering.dart' show ShaderMaskLayer;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls/base.dart';
import 'package:lumit_flutter/widgets/edge_fade.dart';

void main() {
  Widget frame(Widget child) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Center(child: SizedBox(height: 300, child: child)),
        ),
      );
  Widget list(int rows) => ListView(
      primary: false,
      children: [for (var i = 0; i < rows; i++) SizedBox(height: 40, child: Text('$i'))]);

  testWidgets('a list inside a popup fades its own ends and leaves the popup solid', (t) async {
    await t.pumpWidget(frame(EdgeFade(
      axis: Axis.vertical,
      child: SingleChildScrollView(
        child: SizedBox(
          height: 300,
          child: Column(children: [
            const SizedBox(height: 40, child: Text('Search')),
            Expanded(child: EdgeFade(axis: Axis.vertical, child: list(40))),
          ]),
        ),
      ),
    )));
    await t.pump();
    await t.drag(find.byType(ListView), const Offset(0, -200));
    await t.pumpAndSettle();
    expect(find.descendant(of: find.byType(ListView), matching: find.text('0')), findsNothing);
    final ends = find.byType(EdgeFade);
    expect(t.renderObject(ends.first).debugLayer, isNull);
    expect(t.renderObject(ends.last).debugLayer, isA<ShaderMaskLayer>());
  });

  testWidgets('a scroll view still fades at its own ends', (t) async {
    await t.pumpWidget(frame(EdgeFade(axis: Axis.vertical, child: list(40))));
    await t.pump();
    expect(t.renderObject(find.byType(EdgeFade)).debugLayer, isA<ShaderMaskLayer>());
  });
}
