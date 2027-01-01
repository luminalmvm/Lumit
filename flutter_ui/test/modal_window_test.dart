
import 'dart:async';
import 'dart:io';

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart' show showMenuAt;
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  late Workspace workspace;

  setUp(() {
    // Never the developer's own settings file.
    Workspace.storeOverride =
        '${Directory.systemTemp.path}/lumit-modal-window-test.json';
    workspace = Workspace();
    modalPlacementStore = workspace;
  });

  tearDown(() {
    modalPlacementStore = null;
    Workspace.storeOverride = null;
  });

  Widget host({String? id, Size? initialSize, bool ofProject = true}) =>
      Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(
            initialEntries: [
              OverlayEntry(
                builder: (context) => Center(
                  child: GestureDetector(
                    key: const ValueKey('open'),
                    onTap: () => showLumitModal<void>(
                      context: context,
                      id: id,
                      ofProject: ofProject,
                      initialSize: initialSize,
                      minSize: const Size(100, 80),
                      builder: (_) => const FloatSurface(
                        child: SizedBox.expand(
                          child: Text('body', key: ValueKey('body')),
                        ),
                      ),
                    ),
                    child: const SizedBox(
                      width: 40,
                      height: 20,
                      child: Text('open'),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      );

  Future<void> open(WidgetTester tester) async {
    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pump();
  }

  final body = find.byKey(const ValueKey('body'));
  final grip = find.byKey(const ValueKey('window-resize-grip'));

  test('a window placed beside what is in use covers as little of it as it can', () {
    const room = Size(1480, 900);
    Rect put(List<Rect> used, {Size room = room}) {
      final (at, size) = placeBeside(
          used, room, const Size(560, 580), const Size(480, 470));
      return Rect.fromCenter(
          center: room.center(at), width: size.width, height: size.height);
    }

    const middle = Rect.fromLTRB(500, 80, 880, 300);
    final free = put([middle]);
    expect(free.size, const Size(560, 580));
    expect(free.overlaps(middle), isFalse);

    const wide = Rect.fromLTRB(414, 86, 1066, 452);
    final over = put([wide]).intersect(wide);
    expect(over.width * over.height, lessThan(wide.width * wide.height * 0.02));

    const rows = Rect.fromLTRB(0, 86, 410, 560);
    expect(put([wide, rows]).overlaps(rows), isFalse);

    final small = put([const Rect.fromLTRB(0, 0, 300, 200)],
        room: const Size(400, 300));
    expect(small.size, const Size(376, 276));
  });

  testWidgets('where it was left is remembered, and reopening lands there',
      (tester) async {
    await tester.pumpWidget(host(id: 'test-window'));
    await open(tester);
    final centred = tester.getCenter(body);
    await tester.drag(body, const Offset(50, 30));
    await tester.pump();

    expect(workspace.windowPlacements['test-window']?.offset,
        const Offset(50, 30));

    await tester.tapAt(const Offset(5, 5));
    await tester.pump();
    expect(body, findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(body, findsNothing);
    await open(tester);

    expect(tester.getCenter(body) - centred, const Offset(50, 30),
        reason: 'it opens where it was left');
  });

  testWidgets('a two-finger swipe neither moves nor sizes a window',
      (tester) async {
    await tester.pumpWidget(host(initialSize: const Size(300, 200)));
    await open(tester);
    final before = tester.getRect(body);
    final corner = find.byKey(const ValueKey('window-resize-grip-left-top'));
    for (final target in [body, grip, corner]) {
      final at = tester.getCenter(target);
      final pad = await tester.createGesture(kind: PointerDeviceKind.trackpad);
      await pad.panZoomStart(at);
      await pad.panZoomUpdate(at, pan: const Offset(60, 40));
      await tester.pump();
      await pad.panZoomEnd();
      await tester.pump();
      expect(tester.getRect(body), before);
    }
  });

  testWidgets('a window closes the menu it opens over', (tester) async {
    await tester.pumpWidget(host(id: 'test-window'));
    final from = tester.element(find.byKey(const ValueKey('open')));
    unawaited(showMenuAt<void>(
        context: from,
        position: const Offset(10, 10),
        rows: (_) => [MenuRow(onPressed: () {}, child: const Text('row'))]));
    await tester.pump();
    expect(find.text('row'), findsOneWidget);
    unawaited(showLumitModal<void>(
        context: from, builder: (_) => const Text('over')));
    await tester.pump();
    expect(find.text('over'), findsOneWidget);
    expect(find.text('row'), findsNothing);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
  });

  testWidgets('every corner resizes, and the opposite one stays put',
      (tester) async {
    for (final (key, by, opposite) in [
      ('', const Offset(80, 60), (Rect r) => r.topLeft),
      ('-left-top', const Offset(-80, -60), (Rect r) => r.bottomRight),
      ('-right-top', const Offset(80, -60), (Rect r) => r.bottomLeft),
      ('-left-bottom', const Offset(-80, 60), (Rect r) => r.topRight),
    ]) {
      final id = 'sized-window$key';
      await tester.pumpWidget(const SizedBox());
      await tester
          .pumpWidget(host(id: id, initialSize: const Size(300, 200)));
      await open(tester);
      final before = tester.getRect(find.byType(FloatSurface));
      expect(before.size, const Size(300, 200));

      await tester.drag(
          find.byKey(ValueKey('window-resize-grip$key')), by);
      await tester.pump();

      final after = tester.getRect(find.byType(FloatSurface));
      expect(after.size, const Size(380, 260), reason: id);
      expect(opposite(after), opposite(before), reason: id);
      expect(workspace.windowPlacements[id]?.size, const Size(380, 260));
    }
  });

  testWidgets('an app window smaller than the minimum still opens it',
      (tester) async {
    tester.view.physicalSize = const Size(90, 70);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
        host(id: 'small-window', initialSize: const Size(300, 200)));
    await open(tester);

    expect(tester.takeException(), isNull);
    expect(tester.getSize(find.byType(FloatSurface)), const Size(90, 70));
  });

  testWidgets('a window stays whole when the app window shrinks',
      (tester) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1480, 900);
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
        host(id: 'moved-window', initialSize: const Size(300, 200)));
    await open(tester);
    await tester.drag(body, const Offset(-560, 300));
    await tester.pump();

    const small = Size(500, 400);
    tester.view.physicalSize = small;
    await tester.pump();
    final at = tester.getRect(find.byType(FloatSurface));
    expect(at, const Rect.fromLTWH(0, 200, 300, 200));
  });

  /// The panels hang their keyboard commands off the hardware keyboard, so
  /// they have to be told a window is up — and told it is gone again
  /// however it left, including having its tree taken down under it. A count
  /// that stuck above zero would leave the keyboard dead for the session.
  testWidgets('a window holds the keyboard while it is open, then gives it back',
      (tester) async {
    final behind = FocusNode(), inside = FocusNode();
    addTearDown(behind.dispose);
    addTearDown(inside.dispose);
    late BuildContext under;
    late void Function(void) close;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: FocusScope(
          autofocus: true,
          child: Overlay(initialEntries: [
            OverlayEntry(builder: (context) {
              under = context;
              return Focus(focusNode: behind, child: const Text('behind'));
            }),
          ]),
        ),
      ),
    ));
    behind.requestFocus();
    await tester.pump();
    unawaited(showLumitModal<void>(
      context: under,
      builder: (done) {
        close = done;
        return Focus(focusNode: inside, child: const Text('inside'));
      },
    ));
    await tester.pump();
    await tester.pump();
    expect(behind.hasFocus, isFalse);

    FocusManager.instance.primaryFocus!.nextFocus();
    await tester.pump();
    expect(inside.hasFocus, isTrue);

    close(null);
    await tester.pump();
    await tester.pump();
    expect(behind.hasFocus, isTrue);
  });

  testWidgets('a window says it is open, and stops when it goes',
      (tester) async {
    await tester.pumpWidget(
        host(id: 'test-window', initialSize: const Size(200, 150)));
    expect(lumitModalOpen, isFalse);

    await open(tester);
    expect(lumitModalOpen, isTrue);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(body, findsNothing, reason: 'the window went');
    expect(lumitModalOpen, isFalse, reason: 'dismissing closed it');

    await open(tester);
    expect(lumitModalOpen, isTrue);
    await tester.pumpWidget(const SizedBox());
    expect(lumitModalOpen, isFalse,
        reason: 'and so did the tree going away under it');
  });

  /// A window outlives whatever raised it — a menu item that closed as it
  /// opened, a dialogue that put another one up on its way out. The window's
  /// own furniture must therefore not be reading anything off the opener's
  /// context: the scrim did, and the first rebuild after the opener went
  /// filled the screen with "looking up a deactivated widget's ancestor is
  /// unsafe" (the error seen after an export).
  testWidgets('a window outlives the widget that opened it', (tester) async {
    var opener = true;
    final tick = ValueNotifier<int>(0);
    addTearDown(tick.dispose);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: ValueListenableBuilder<int>(
          valueListenable: tick,
          builder: (_, __, ___) => Overlay(
            initialEntries: [
              OverlayEntry(
                builder: (_) => opener
                    ? Builder(
                        builder: (context) => Center(
                          child: GestureDetector(
                            key: const ValueKey('open'),
                            behavior: HitTestBehavior.opaque,
                            onTap: () => showLumitModal<void>(
                              context: context,
                              builder: (_) => const FloatSurface(
                                child: SizedBox.expand(
                                  child: Text('body', key: ValueKey('body')),
                                ),
                              ),
                            ),
                            child: const SizedBox(width: 40, height: 20),
                          ),
                        ),
                      )
                    : const SizedBox(),
              ),
            ],
          ),
        ),
      ),
    ));

    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pump();
    expect(body, findsOneWidget);

    opener = false;
    tick.value++;
    await tester.pump();
    tick.value++;
    await tester.pump();

    expect(tester.takeException(), isNull,
        reason: 'the window draws off its own context, not the opener\'s');
    expect(body, findsOneWidget, reason: 'and it is still there');
  });

  testWidgets('a window goes with its project, and one of its own stays',
      (tester) async {
    for (final ofProject in [true, false]) {
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(host(ofProject: ofProject));
      await open(tester);
      expect(body, findsOneWidget);
      dismissProjectModals();
      await tester.pump();
      expect(body, ofProject ? findsNothing : findsOneWidget);
    }
  });
}
