import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/fx_section.dart';
import 'package:lumit_flutter/widgets/name_with_action.dart';

const column = 120.0;
const button = 18.0;

class _CountedName extends SingleChildRenderObjectWidget {
  const _CountedName({required super.child});

  @override
  _RenderCountedName createRenderObject(BuildContext context) =>
      _RenderCountedName();
}

class _RenderCountedName extends RenderProxyBox {
  int layouts = 0;

  @override
  void performLayout() {
    layouts++;
    super.performLayout();
  }
}

void main() {
  final add = FocusNode();
  tearDownAll(add.dispose);
  var added = 0, picked = 0;

  Future<void> row(WidgetTester tester, double name,
      {TextDirection direction = TextDirection.ltr}) async {
    added = picked = 0;
    await tester.pumpWidget(Directionality(
      textDirection: direction,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: column,
          height: 24,
          child: FxRowHoverRegion(
            child: FxLabelAction(
              action: FxQuiet(
                child: Focus(
                  focusNode: add,
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () => added++,
                    child: const SizedBox(
                        key: ValueKey('add'), width: button, height: button),
                  ),
                ),
              ),
              child: Builder(
                builder: (context) => FxLabelAction.beside(
                  context,
                  GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () => picked++,
                    child: _CountedName(
                      child: ConstrainedBox(
                        key: const ValueKey('name'),
                        constraints: BoxConstraints(maxWidth: name),
                        child: const SizedBox(width: 400, height: 14),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    ));
  }

  Rect rect(WidgetTester tester, String key) =>
      tester.getRect(find.byKey(ValueKey(key)));
  double opacity(WidgetTester tester) => tester
      .widget<Opacity>(find.ancestor(
          of: find.byKey(const ValueKey('add')), matching: find.byType(Opacity)))
      .opacity;
  final clipped = paints..clipRect(rect: const Rect.fromLTRB(0, 0, 102, 18));

  Future<TestGesture> point(WidgetTester tester, Offset at) async {
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: const Offset(600, 500));
    addTearDown(mouse.removePointer);
    await mouse.moveTo(at);
    await tester.pump();
    return mouse;
  }

  testWidgets('a long name has the whole column until its row is pointed at',
      (tester) async {
    await row(tester, 400);
    final counted =
        tester.renderObject<_RenderCountedName>(find.byType(_CountedName));
    final before = rect(tester, 'name'), place = rect(tester, 'add');
    expect(before.width, column);
    expect(place.right, column);
    expect(opacity(tester), 0);
    expect(find.byType(NameWithAction), isNot(clipped));

    final layouts = counted.layouts;
    final mouse = await point(tester, const Offset(40, 9));
    expect(opacity(tester), 1);
    expect(rect(tester, 'name'), before);
    expect(rect(tester, 'add'), place);
    expect(counted.layouts, layouts);
    expect(find.byType(NameWithAction), clipped);

    await mouse.moveTo(const Offset(600, 500));
    await tester.pump();
    expect(opacity(tester), 0);
    expect(counted.layouts, layouts);
    expect(find.byType(NameWithAction), isNot(clipped));
  });

  testWidgets('a short name keeps the button beside it', (tester) async {
    await row(tester, 50);
    final name = rect(tester, 'name'), place = rect(tester, 'add');
    expect(name.width, 50);
    expect(place.left, name.right);
    await point(tester, const Offset(20, 9));
    expect(rect(tester, 'name'), name);
    expect(rect(tester, 'add'), place);
    expect(find.byType(NameWithAction), isNot(clipped));
  });

  testWidgets('a name that only just fits is whole', (tester) async {
    await row(tester, column);
    expect(rect(tester, 'name').width, column);
  });

  testWidgets('keyboard focus shows the button as well', (tester) async {
    await row(tester, 400);
    add.requestFocus();
    await tester.pump();
    await tester.pump();
    expect(opacity(tester), 1);
    expect(find.byType(NameWithAction), clipped);
    add.unfocus();
    await tester.pump();
    await tester.pump();
    expect(opacity(tester), 0);
    expect(find.byType(NameWithAction), isNot(clipped));
  });

  testWidgets('the end of a long name answers for what is shown there',
      (tester) async {
    await row(tester, 400);
    await tester.tapAt(const Offset(column - 4, 9));
    expect((picked, added), (1, 0));
    await point(tester, const Offset(40, 9));
    await tester.tapAt(const Offset(column - 4, 9),
        kind: PointerDeviceKind.mouse);
    expect((picked, added), (1, 1));
  });

  testWidgets('a language written right to left is mirrored', (tester) async {
    await row(tester, 50, direction: TextDirection.rtl);
    expect(rect(tester, 'name').right, column);
    expect(rect(tester, 'add').right, rect(tester, 'name').left);
    await row(tester, 400, direction: TextDirection.rtl);
    expect(rect(tester, 'name').width, column);
    expect(rect(tester, 'add').left, 0);
  });
}
