import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/portfolio_page_view.dart';
import 'package:lumit_flutter/shell/portfolio_shelf.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/portfolio.dart';
import 'package:lumit_flutter/state/reviews.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  Future<void> show(WidgetTester tester, Widget child) => tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: MediaQuery(
            data: const MediaQueryData(size: Size(800, 600)),
            child: ThemeScope(
              theme: LumitTheme.dark(),
              animationLevel: AnimationLevel.none,
              showTooltips: false,
              child: Overlay(
                  initialEntries: [OverlayEntry(builder: (context) => child)]),
            ),
          ),
        ),
      );

  testWidgets('typing in Find leaves the page alone', (tester) async {
    final portfolio = PortfolioState(AccountState());
    addTearDown(portfolio.dispose);
    final focus = FocusNode();
    addTearDown(focus.dispose);
    final did = <String>[];
    await show(
      tester,
      SizedBox(
        width: 240,
        child: PortfolioShelf(
          links: [
            for (var i = 0; i < 13; i++)
              Review(
                id: 'r$i',
                url: '',
                title: 'Cut $i',
                versions: [
                  ReviewVersion.from({'n': 1, 'created': i, 'state': 'ready'})
                ],
              ),
          ],
          portfolio: portfolio,
          editable: true,
          unticksOnly: false,
          at: 'r0',
          focus: focus,
          onAt: (_) {},
          onTick: (_, __) => did.add('tick'),
          onGoTo: (_) => did.add('go'),
          onHeading: () => did.add('heading'),
          onSend: () {},
          onPage: () => did.add('page'),
          onMenu: (_, __) {},
        ),
      ),
    );
    tester.state<PortfolioShelfState>(find.byType(PortfolioShelf)).find();
    await tester.pump();
    for (final key in [
      LogicalKeyboardKey.keyH,
      LogicalKeyboardKey.space,
      LogicalKeyboardKey.arrowRight,
    ]) {
      await tester.sendKeyEvent(key);
    }
    expect(did, isEmpty);
  });

  testWidgets('dragging across a title being edited leaves the piece in place',
      (tester) async {
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final did = <String>[];
    void none(Object? a, [Object? b]) {}
    await show(
      tester,
      SingleChildScrollView(child: PortfolioPageView(
        page: const PortfolioPage(),
        items: const [
          PortfolioHeading('Work in progress'),
          PortfolioHeading('Older'),
        ],
        name: 'A',
        width: 760,
        light: false,
        editable: true,
        chosen: 0,
        editing: 'heading:0',
        hooks: PortfolioPageHooks(
          choose: none,
          open: none,
          edit: none,
          keep: none,
          link: none,
          picture: none,
          available: () {},
          feature: none,
          remove: none,
          drop: (_, __) => did.add('drop'),
          dropLead: (_) => did.add('drop'),
          menu: none,
          accepting: () => true,
        ),
        keys: {},
        rows: {},
      )),
    );
    await tester.pump();
    final field = tester.getRect(find.byType(EditableText));
    final to = tester
        .getCenter(find.byKey(const ValueKey<String>('portfolio-heading-1')));
    final mouse = await tester.startGesture(field.centerLeft + const Offset(4, 0),
        kind: PointerDeviceKind.mouse);
    for (var i = 0; i < 4; i++) {
      await mouse.moveBy(const Offset(0, 1.5));
      await tester.pump();
    }
    await mouse.moveTo(to);
    await tester.pump();
    await mouse.up();
    await tester.pump();
    expect(did, isEmpty);
  });
}
