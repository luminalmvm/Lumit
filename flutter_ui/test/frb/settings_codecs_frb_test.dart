import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/shell/settings_window_frb.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  late LumitUiState ui;

  Future<void> open(WidgetTester tester,
      {String? row, Size size = const Size(1000, 560)}) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final p = freshProject();
    ui = p.uiState;
    await tester.pumpWidget(Shortcuts(
      shortcuts: WidgetsApp.defaultShortcuts,
      child: Actions(
        actions: WidgetsApp.defaultActions,
        child: hostPanel(
          child: Builder(
            builder: (context) => HouseButton(
              key: const ValueKey('open-settings'),
              onPressed: () => showSettingsWindowFrb(context,
                  initialPage: SettingsPage.export, row: row),
              child: const Text('Open'),
            ),
          ),
          state: p.state,
          uiState: p.uiState,
          size: size,
        ),
      ),
    ));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('open-settings')));
    await tester.pumpAndSettle();
  }

  final box = find.byKey(const ValueKey('settings-codecs'));
  Finder button(String codec) => find.byKey(ValueKey('settings-codec-$codec'));

  ScrollPosition position(WidgetTester tester, Finder within) => tester
      .state<ScrollableState>(
          find.descendant(of: within, matching: find.byType(Scrollable)).first)
      .position;

  bool whole(WidgetTester tester, String codec) {
    final (row, shown) = (tester.getRect(button(codec)), tester.getRect(box));
    return row.top >= shown.top && row.bottom <= shown.bottom;
  }

  testWidgets('the wheel turns the box, then the page at either end',
      (tester) async {
    await open(tester, row: 'Codecs', size: const Size(740, 480));
    final list = position(tester, box);
    final page =
        position(tester, find.byKey(const ValueKey('settings-body-export')));
    expect(list.maxScrollExtent, greaterThan(150));
    expect(page.maxScrollExtent, greaterThan(0));
    final pointer = TestPointer(1, PointerDeviceKind.mouse);
    var at = Duration.zero;
    Future<void> wheel(double by, {int after = 400}) async {
      at += Duration(milliseconds: after);
      pointer.hover(tester.getCenter(box), timeStamp: at);
      await tester.sendEventToBinding(
          pointer.scroll(Offset(0, by), timeStamp: at));
      await tester.pumpAndSettle();
    }

    final held = page.pixels;
    await wheel(60);
    expect((list.pixels, page.pixels), (60, held));
    await wheel(2000);
    expect((list.pixels, page.pixels), (list.maxScrollExtent, held));
    await wheel(-2000);
    expect((list.pixels, page.pixels), (0, held));
    await wheel(-40, after: 50);
    expect(page.pixels, held, reason: 'the turn that reached the end stops there');
    await wheel(-40);
    expect((list.pixels, page.pixels), (0, held - 40));
  });

  testWidgets('the keyboard reaches every codec and adds it', (tester) async {
    await open(tester);
    final codecs = [for (final c in exportExtras) c.codec];
    expect(codecs, hasLength(10));
    expect(whole(tester, codecs.first) && !whole(tester, codecs[4]), isTrue);
    bool focused() {
      var found = false;
      FocusManager.instance.primaryFocus!.context!
          .visitAncestorElements((above) {
        found = above.widget.key == ValueKey('settings-codec-${codecs.first}');
        return !found;
      });
      return found;
    }

    for (var i = 0; i < 80 && !focused(); i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pumpAndSettle();
    }
    expect(focused(), isTrue);
    for (final codec in codecs) {
      expect(whole(tester, codec), isTrue, reason: codec);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      expect(ui.workspace.addedCodecs.last, codec);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pumpAndSettle();
    }
    expect(find.descendant(of: box, matching: find.text('Add')), findsNothing);
  });

  testWidgets('a codec opens in view, and the page can be reset',
      (tester) async {
    await open(tester, row: 'Ut Video');
    expect(whole(tester, 'utvideo'), isTrue);
    await tester.tap(button('utvideo'));
    await tester.pumpAndSettle();
    expect(ui.workspace.addedCodecs, ['utvideo']);
    expect(find.descendant(of: button('utvideo'), matching: find.text('Remove')),
        findsOneWidget);
    await tester.tap(button('utvideo'));
    await tester.pumpAndSettle();
    expect(ui.workspace.addedCodecs, isEmpty);
  });

  test('what was added is kept with this person, off until then', () {
    final workspace = Workspace();
    expect(workspace.addedCodecs, isEmpty);
    workspace
      ..applyJson({'added_codecs': ['ffv1', 3, 'mp3']})
      ..setCodecAdded('dnxhr', true)
      ..setCodecAdded('mp3', false);
    expect(workspace.toJson()['added_codecs'], ['ffv1', 'dnxhr']);
    workspace.applyJson({});
    expect(workspace.addedCodecs, isEmpty);
  });
}
