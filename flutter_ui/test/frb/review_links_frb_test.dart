import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/review_links_window.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/reviews.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a reply that is not sent goes back in its field',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = freshProject();
    p.uiState.account.account =
        const CloudAccount(id: '1', email: 'a@example.com', name: 'Ana');
    final reviews = p.uiState.reviews;
    reviews.links = const [
      Review(
          id: 'link',
          url: 'https://example.com/link',
          title: 'Scene',
          versions: [ReviewVersion(n: 1, width: 1920, height: 1080)]),
    ];
    await tester.pumpWidget(hostPanel(
      child: Builder(
        builder: (context) => HouseButton(
          key: const ValueKey('open'),
          onPressed: () => showReviewLinks(context),
          child: const Text('Open'),
        ),
      ),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1200, 900),
    ));
    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pumpAndSettle();
    reviews.comments = const [
      ReviewComment(id: 'c', name: 'Ben', text: 'Slower here'),
    ];
    reviews.reading = false;
    reviews.notifyListeners();
    await tester.pumpAndSettle();

    await tester.tap(find.text('Slower here'), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reply'));
    await tester.pumpAndSettle();
    final field = find.descendant(
        of: find.byKey(const ValueKey('review-reply')),
        matching: find.byType(EditableText));
    await tester.enterText(field, 'By how much?');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey('review-error')), findsOneWidget);
    expect(tester.widget<EditableText>(field).controller.text, 'By how much?');
    await reviews.watch(null);
    await tester.pump(const Duration(seconds: 11));
  });
}
