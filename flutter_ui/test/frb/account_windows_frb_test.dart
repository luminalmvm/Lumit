import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/library_parts.dart';
import 'package:lumit_flutter/shell/script_dialog_frb.dart';
import 'package:lumit_flutter/shell/sign_in_window.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

class _Unconfirmed extends AccountState {
  int asked = 0;

  _Unconfirmed() {
    config = const CloudConfig(email: true);
  }

  @override
  Future<CloudConfig?> loadConfig() async => config;

  @override
  Future<void> signIn(String email, String password) async {
    asked++;
    throw const CloudError('unverified', 403);
  }
}

class _Ui extends LumitUiState {
  @override
  // ignore: overridden_fields
  final AccountState account = _Unconfirmed();

  _Ui(super.state) : super(workspace: Workspace());
}

void main() {
  setUpAll(initEngineForTests);

  testWidgets('another code can be sent to an account waiting for its first',
      (tester) async {
    final p = freshProject();
    final ui = _Ui(p.state);
    settleProgressOf(ui);
    addTearDown(ui.dispose);
    await tester.pumpWidget(hostPanel(
      size: const Size(900, 800),
      child: Builder(
        builder: (context) => HouseButton(
          key: const ValueKey('open'),
          onPressed: () => showSignIn(context),
          child: const Text('open'),
        ),
      ),
      state: p.state,
      uiState: ui,
    ));
    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), anything,
        reason: 'the test font is wide enough to run the links row over');
    Finder field(String id) => find.descendant(
        of: find.byKey(ValueKey('sign-in-$id')),
        matching: find.byType(EditableText));
    await tester.enterText(field('email'), 'ana@example.com');
    await tester.enterText(field('password'), 'a long password');
    await tester.tap(find.byKey(const ValueKey('sign-in-action')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sign-in-resend')));
    await tester.pumpAndSettle();
    expect((ui.account as _Unconfirmed).asked, 2);
    expect(find.text(l10n.signInResent), findsOneWidget);
  });

  testWidgets('the storage bar fills', (tester) async {
    final p = freshProject();
    await tester.pumpWidget(hostPanel(
      child: const Center(
          child: LibraryStorage((bytes: 50, limit: 100, library: 25))),
      state: p.state,
      uiState: p.uiState,
    ));
    final bars = find.descendant(
        of: find.byType(LibraryStorage),
        matching: find.byType(FractionallySizedBox));
    expect(tester.getSize(bars.first), const Size(60, 4));
    expect(tester.getSize(bars.last), const Size(30, 4));
  });

  testWidgets('a tall script window scrolls to its buttons', (tester) async {
    final p = freshProject();
    String? pressed;
    await tester.pumpWidget(hostPanel(
      size: const Size(800, 600),
      child: Center(
        child: ScriptWindow(
          tree: {
            'text': 'Tall',
            'children': [
              {
                'id': 'fixed',
                'type': 'edittext',
                'text': 'Fixed',
                'readonly': true,
              },
              for (var i = 0; i < 40; i++)
                {'id': 't$i', 'type': 'statictext', 'text': 'Line $i'},
              {'id': 'go', 'type': 'button', 'role': 'ok', 'text': 'OK'},
            ],
          },
          onEvent: (id, _) => pressed = id,
          onDismiss: () {},
        ),
      ),
      state: p.state,
      uiState: p.uiState,
    ));
    expect(tester.takeException(), isNull);
    expect(
        tester
            .widget<EditableText>(find.descendant(
                of: find.byKey(const ValueKey('script-fixed')),
                matching: find.byType(EditableText)))
            .readOnly,
        isTrue);
    await tester.ensureVisible(find.byKey(const ValueKey('script-go')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('script-go')));
    await tester.pumpAndSettle();
    expect(pressed, 'go');
  });
}
