import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/state/app_state.dart' show LumitNotice;
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/notice_stack.dart';

String _long(int length, {String slash = '/', String file = 'kiriko final.lum'}) {
  final head = slash == '/' ? '/Users/luminal' : r'C:\Users\luminal';
  final out = StringBuffer(head);
  for (var n = 1; out.length + 12 + file.length < length; n++) {
    out.write('${slash}Shoot day $n');
  }
  final gap = length - out.length - file.length - 2;
  return '$out$slash${'x' * gap}$slash$file';
}

const _smallest = Size(840, 560);
const _words = ValueKey('notice-message');

void main() {
  Future<void> pump(WidgetTester tester, List<LumitNotice> notices,
      {LumitTheme? theme,
      TextDirection direction = TextDirection.ltr,
      double scale = 1}) async {
    tester.view
      ..physicalSize = _smallest
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(ThemeScope(
      theme: theme ?? LumitTheme.dark(),
      animationLevel: AnimationLevel.none,
      showTooltips: false,
      child: Directionality(
        textDirection: direction,
        child: MediaQuery(
          data: MediaQueryData(
              size: _smallest, textScaler: TextScaler.linear(scale)),
          child: Overlay(initialEntries: [
            OverlayEntry(
              builder: (_) => Stack(children: [
                PositionedDirectional(
                  end: 14,
                  bottom: 28,
                  child: NoticeStack(notices: notices, onDismiss: (_) {}),
                ),
              ]),
            ),
          ]),
        ),
      ),
    ));
    await tester.pumpAndSettle();
  }

  LumitNotice failed(String path) =>
      LumitNotice(l10n.couldNotOpen(path), error: true, path: path);

  String shown(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(_words)).data!;

  for (final (name, theme) in [
    ('dark', LumitTheme.dark()),
    ('dark blue', LumitTheme.darkBlue()),
  ]) {
    testWidgets('a path of 200 characters fits the smallest window, $name',
        (tester) async {
      final path = _long(200);
      expect(path.length, 200);
      await pump(tester, [failed(path)], theme: theme);

      final lines = shown(tester).split('\n');
      expect(lines.join(), 'Open failed: $path', reason: 'nothing is cut');
      expect(lines.length, greaterThan(2));
      expect(lines.last, endsWith('kiriko final.lum'),
          reason: 'the file stays in one piece');
      for (final line in lines.take(lines.length - 1)) {
        expect(line, anyOf(endsWith('/'), endsWith(' ')));
      }
      final card = tester.getRect(find.byKey(const ValueKey('notice-stack')));
      final text = tester.getRect(find.byKey(_words));
      expect(card.top, greaterThan(0));
      expect(text.top, greaterThanOrEqualTo(card.top));
      expect(text.bottom, lessThanOrEqualTo(card.bottom));
      final box = tester.renderObject<RenderBox>(find.byKey(_words));
      expect(box.constraints.maxWidth,
          greaterThanOrEqualTo(NoticeStack.words),
          reason: 'the lines were broken for no more room than there is');
      expect(
          tester.getRect(find.byKey(const ValueKey('notice-close'))).bottom,
          lessThan(_smallest.height));
    });
  }

  testWidgets('a screen reader hears the message once, whole', (tester) async {
    final handle = tester.ensureSemantics();
    final path = _long(200);
    await pump(tester, [failed(path)]);
    expect(find.bySemanticsLabel('Open failed: $path'), findsOneWidget);
    handle.dispose();
  });

  testWidgets('a path from Windows breaks at its slashes', (tester) async {
    final path = _long(120, slash: r'\');
    await pump(tester, [failed(path)]);
    final lines = shown(tester).split('\n');
    expect(lines.join(), 'Open failed: $path');
    expect(lines.last, endsWith('kiriko final.lum'));
    for (final line in lines.take(lines.length - 1)) {
      expect(line, anyOf(endsWith(r'\'), endsWith(' ')));
    }
  });

  testWidgets('a path in Arabic keeps its order on every line',
      (tester) async {
    await pump(tester, [failed(_long(120))], direction: TextDirection.rtl);
    for (final line in shown(tester).split('\n')) {
      expect('\u2066'.allMatches(line).length,
          '\u2069'.allMatches(line).length);
    }
  });

  testWidgets('three long paths stay inside the smallest window when open',
      (tester) async {
    await pump(
        tester,
        [for (var n = 0; n < 3; n++) failed(_long(900, file: 'take $n.lum'))],
        scale: 1.5);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: Offset.zero);
    await mouse.moveTo(
        tester.getCenter(find.byKey(const ValueKey('notice-stack'))));
    await tester.pumpAndSettle();
    final stack = tester.getRect(find.byKey(const ValueKey('notice-stack')));
    expect(stack.top, greaterThanOrEqualTo(0));
    final close = find.byKey(const ValueKey('notice-close'));
    expect(close, findsNWidgets(3));
    for (var n = 0; n < 3; n++) {
      expect(stack.contains(tester.getCenter(close.at(n))), isTrue);
    }
    expect(tester.takeException(), isNull);
  });

  testWidgets('a notice without a path keeps its height', (tester) async {
    await pump(tester, [const LumitNotice('Save failed', error: true)]);
    expect(tester.getSize(find.byKey(const ValueKey('notice-stack'))).height,
        NoticeStack.cardHeight);
  });

  test('the path goes after words that do not hold it', () {
    expect(namingFile('Save failed', '/a/b.lum'), 'Save failed: /a/b.lum');
    expect(namingFile('Open failed: /a/b.lum', '/a/b.lum'),
        'Open failed: /a/b.lum');
    expect(namingFile('Nicht gelesen.', '/a/b.lum'), 'Nicht gelesen: /a/b.lum');
  });
}
