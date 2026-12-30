// One active menu chain at a time.
//
// The bug this pins: every menu, dropdown and picker used to push an overlay
// entry of its own, with a click-away barrier of its own and no knowledge of
// the others. Moving the pointer quickly across the menu bar, an Add-effect
// list and a picker left several menus on screen at once, each wanting its own
// click to dismiss. `showLumitPopup` now keeps one chain: opening a popup from
// outside every open popup replaces the chain, opening one from *inside* a
// popup extends it, and one click away — or one Escape — takes the lot.

import 'package:flutter/gestures.dart'
    show PointerDeviceKind, kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  var downs = 0;
  Widget host() => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(
            initialEntries: [
              OverlayEntry(
                builder: (_) => Listener(
                  behavior: HitTestBehavior.opaque,
                  onPointerDown: (_) => downs++,
                  child: const Align(
                    alignment: Alignment.topLeft,
                    child: SizedBox(
                      key: ValueKey('anchor'),
                      width: 40,
                      height: 20,
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      );

  void open(BuildContext context, String label, {Offset at = Offset.zero}) {
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) => FloatSurface(
        child: MenuRow(
          key: ValueKey<String>('row-$label'),
          onPressed: () => close(null),
          child: Text(label),
        ),
      ),
    );
  }

  tearDown(closeLumitPopups);

  testWidgets('a menu carries on when the row it opened from has gone',
      (tester) async {
    final row = ValueNotifier<bool>(true);
    addTearDown(row.dispose);
    addTearDown(tester.view.reset);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (_) => ValueListenableBuilder<bool>(
              valueListenable: row,
              builder: (_, on, __) => on
                  ? const SizedBox(key: ValueKey('row'))
                  : const SizedBox(),
            ),
          ),
        ]),
      ),
    ));
    final from = tester.element(find.byKey(const ValueKey('row')));
    final chosen = <String>[];
    showLumitPopup<String>(
      context: from,
      position: Offset.zero,
      builder: (close) => SizedBox(
        width: 100 + ThemeScope.of(from).theme.tokens.rSm,
        child: Builder(
          builder: (item) => HouseButton(
            onPressed: () => showLumitPopup<String>(
              context: item,
              position: const Offset(120, 0),
              builder: (_) => HouseButton(
                onPressed: () => close('chosen'),
                child: const Text('Choose'),
              ),
            ),
            child: const Text('More'),
          ),
        ),
      ),
    ).then((v) => chosen.add(v ?? 'nothing'));
    await tester.pump();

    row.value = false;
    await tester.pump();
    expect(from.mounted, isFalse);
    tester.view.physicalSize = const Size(900, 700);
    await tester.pump();
    expect(tester.takeException(), isNull);
    await tester.tap(find.text('More'));
    await tester.pump();
    expect(tester.takeException(), isNull);
    await tester.tap(find.text('Choose'));
    await tester.pump();
    expect(chosen, ['chosen']);
    expect(lumitPopupOpen, isFalse);
  });

  testWidgets('opening a second popup takes the first one down',
      (tester) async {
    await tester.pumpWidget(host());
    final anchor = tester.element(find.byKey(const ValueKey('anchor')));

    open(anchor, 'first');
    await tester.pump();
    expect(find.text('first'), findsOneWidget);

    open(anchor, 'second', at: const Offset(60, 60));
    await tester.pump();
    expect(find.text('first'), findsNothing,
        reason: 'the first chain went when the second one started');
    expect(find.text('second'), findsOneWidget);
  });

  testWidgets('a popup opened from inside one extends the chain',
      (tester) async {
    await tester.pumpWidget(host());
    final anchor = tester.element(find.byKey(const ValueKey('anchor')));

    late BuildContext inside;
    showLumitPopup<void>(
      context: anchor,
      position: Offset.zero,
      builder: (close) => FloatSurface(
        child: Builder(builder: (context) {
          inside = context;
          return const Text('parent');
        }),
      ),
    );
    await tester.pump();

    open(inside, 'flyout', at: const Offset(60, 60));
    await tester.pump();
    expect(find.text('parent'), findsOneWidget,
        reason: 'a flyout is part of its menu, not a menu that replaces it');
    expect(find.text('flyout'), findsOneWidget);
  });

  testWidgets('one click away dismisses the whole chain', (tester) async {
    await tester.pumpWidget(host());
    final anchor = tester.element(find.byKey(const ValueKey('anchor')));

    late BuildContext inside;
    showLumitPopup<void>(
      context: anchor,
      position: Offset.zero,
      builder: (close) => FloatSurface(
        child: Builder(builder: (context) {
          inside = context;
          return const Text('parent');
        }),
      ),
    );
    await tester.pump();
    open(inside, 'flyout', at: const Offset(60, 60));
    await tester.pump();
    expect(lumitPopupOpen, isTrue);

    await tester.tapAt(const Offset(400, 500));
    await tester.pump();
    expect(find.text('parent'), findsNothing);
    expect(find.text('flyout'), findsNothing);
    expect(lumitPopupOpen, isFalse,
        reason: 'one click away, not one per menu that happened to be open');
  });

  testWidgets('a right-click away with a flyout up reaches what is under it',
      (tester) async {
    await tester.pumpWidget(host());
    final anchor = tester.element(find.byKey(const ValueKey('anchor')));

    late BuildContext inside;
    showLumitPopup<void>(
      context: anchor,
      position: Offset.zero,
      builder: (close) => FloatSurface(
        child: Builder(builder: (context) {
          inside = context;
          return const Text('parent');
        }),
      ),
    );
    await tester.pump();
    open(inside, 'flyout', at: const Offset(60, 60));
    await tester.pump();
    downs = 0;

    await tester.tapAt(const Offset(400, 500), buttons: kSecondaryButton);
    await tester.pump();
    expect(lumitPopupOpen, isFalse);
    expect(downs, 1, reason: 'handed on once, to what was clicked');
  });

  testWidgets('a press away shuts the popup and drags what is under it',
      (tester) async {
    var dragged = Offset.zero;
    var taps = 0;
    late BuildContext under;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (_) => GestureDetector(
              behavior: HitTestBehavior.opaque,
              onPanUpdate: (d) => dragged += d.delta,
              onTap: () => taps++,
              child: Align(
                alignment: Alignment.topLeft,
                child: Builder(builder: (context) {
                  under = context;
                  return GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () =>
                        open(context, 'list', at: const Offset(0, 20)),
                    child: const SizedBox(width: 40, height: 20),
                  );
                }),
              ),
            ),
          ),
          OverlayEntry(
            builder: (_) => Align(
              alignment: Alignment.topRight,
              child: Builder(
                builder: (context) => GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTapUp: (d) =>
                      open(context, 'swatch', at: d.globalPosition),
                  child: const SizedBox(width: 40, height: 20),
                ),
              ),
            ),
          ),
        ]),
      ),
    ));

    open(under, 'list', at: const Offset(0, 20));
    await tester.pump();
    final press = await tester.startGesture(const Offset(400, 500),
        kind: PointerDeviceKind.mouse);
    expect(lumitPopupOpen, isFalse);
    await press.moveBy(const Offset(20, 0));
    await tester.pump();
    await press.moveBy(const Offset(30, 10));
    await tester.pump();
    await press.up();
    expect(dragged, isNot(Offset.zero));
    expect(taps, 0);

    open(under, 'list', at: const Offset(0, 20));
    await tester.pump();
    await tester.tapAt(const Offset(400, 500));
    expect(taps, 1);

    await tester.tapAt(const Offset(10, 10));
    await tester.pump();
    expect(lumitPopupOpen, isTrue);
    await tester.tapAt(const Offset(10, 10));
    await tester.pump();
    expect(lumitPopupOpen, isFalse,
        reason: 'a second click on what opened it shuts it');
    await tester.tapAt(const Offset(10, 10));
    await tester.pump();
    expect(lumitPopupOpen, isTrue);

    await tester.tapAt(const Offset(780, 12));
    await tester.pump();
    expect(find.text('swatch'), findsOneWidget);
    await tester.tapAt(const Offset(770, 8));
    await tester.pump();
    expect(lumitPopupOpen, isFalse,
        reason: 'nor does it reopen where the pointer has moved to');
    await tester.tapAt(const Offset(770, 8));
    await tester.pump();
    expect(find.text('swatch'), findsOneWidget);
  });
}
