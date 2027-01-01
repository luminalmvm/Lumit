import 'dart:ui' show SemanticsAction, Tristate;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

const _proRes = [
  'ProRes 422 Proxy',
  'ProRes 422 LT',
  'ProRes 422',
  'ProRes 422 HQ',
  'ProRes 4444',
  'ProRes 4444 XQ',
];

const _holds = {
  'mp4': ['H.264', 'HEVC', 'AV1'],
  'mov': [
    'H.264',
    'HEVC',
    ..._proRes,
    'HAP',
    'HAP Alpha',
    'HAP Q',
    'Animation',
  ],
  'mkv': ['H.264', 'HEVC', 'AV1', ..._proRes, 'VP9'],
  'webm': ['AV1', 'VP9'],
  'animated': ['GIF', 'WebP', 'WebP lossless'],
  'sequence': ['PNG', 'TIFF', 'OpenEXR'],
  'sound': ['WAV', 'M4A'],
};

const _extras = {
  'mp4': ['MPEG-2'],
  'mov': [
    'CineForm',
    'DNxHR',
    'FFV1',
    'JPEG 2000',
    'MagicYUV',
    'Motion JPEG',
    'MPEG-2',
    'Ut Video',
  ],
  'mkv': [
    'CineForm',
    'DNxHR',
    'FFV1',
    'JPEG 2000',
    'MagicYUV',
    'Motion JPEG',
    'MPEG-2',
    'Ut Video',
  ],
  'sound': ['FLAC', 'MP3'],
};

const _dnxhr = ['dnxhr_lb', 'dnxhr_sq', 'dnxhr_hq', 'dnxhr_hqx', 'dnxhr_444'];

void main() {
  setUpAll(initEngineForTests);

  late List<String> keys;

  Future<void> show(
    WidgetTester tester,
    List<String> from, {
    List<String> added = const [],
    void Function(List<String> terms)? onAdd,
    double height = 900,
  }) async {
    keys = from;
    tester.view.physicalSize = Size(900, height);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final t = LumitTheme.dark();
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        key: UniqueKey(),
        theme: t,
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: DefaultTextStyle(
          style: t.body,
          child: Overlay(initialEntries: [
            OverlayEntry(
              builder: (_) => Align(
                alignment: Alignment.topLeft,
                child: SizedBox(
                  width: 260,
                  child: StatefulBuilder(
                    builder: (context, setState) => ExportFormatBoxes(
                      keys: keys,
                      bytes: (codec) => codec == 'h264' ? 1.04e7 : 6.24e8,
                      added: added,
                      onAdd: onAdd,
                      onChanged: (now) => setState(() => keys = now),
                    ),
                  ),
                ),
              ),
            ),
          ]),
        ),
      ),
    ));
    await tester.pumpAndSettle();
  }

  Future<void> openBox(WidgetTester tester, String box) async {
    await tester.tap(find.byKey(ValueKey<String>('export-$box')));
    await tester.pumpAndSettle();
  }

  Future<void> close(WidgetTester tester) async {
    await tester.tapAt(const Offset(880, 880));
    await tester.pumpAndSettle();
  }

  List<(String, bool)> rows(WidgetTester tester) => [
        for (final row in find.byType(MenuRow).evaluate())
          (
            tester
                .widgetList<Text>(find.descendant(
                    of: find.byWidget(row.widget), matching: find.byType(Text)))
                .first
                .data!,
            (row.widget as MenuRow).enabled,
          ),
      ];

  List<String> offered(WidgetTester tester) => [
        for (final (name, on) in rows(tester))
          if (on) name,
      ];

  Future<void> type(WidgetTester tester, String words) async {
    await tester.enterText(find.byType(HouseTextField), words);
    await tester.pumpAndSettle();
  }

  Future<void> enter(WidgetTester tester) async {
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
  }

  testWidgets('each container offers what the engine writes in it, no more',
      (tester) async {
    expect(exportContainers, _holds.keys);
    final sounds = ['aac', 'pcm', 'opus'];
    for (final MapEntry(key: container, value: held) in _holds.entries) {
      await show(tester, [exportInContainer('h264', container)]);
      await openBox(tester, 'codec');
      expect(offered(tester), held, reason: container);
      expect(rows(tester).length, 22, reason: 'the rest are there, greyed');
      expect(find.byType(MenuDivider), findsOneWidget);
      await close(tester);
    }
    for (final container in ['mp4', 'mov', 'mkv', 'webm']) {
      for (final codec in _holds.values.expand((c) => c).toSet()) {
        final key = _keyOf(codec);
        final fits = _holds[container]!.contains(codec);
        final written = [
          for (final s in sounds)
            if (exportFormatCaps(codec: '$key.$container.$s').video) s,
        ];
        expect(written.isNotEmpty, fits, reason: '$codec in $container');
        if (fits) {
          final now = exportFormatKey(key, container)!;
          expect(exportFormatCaps(codec: now).video, isTrue);
          expect(exportSoundsOf(now), written, reason: now);
        }
      }
    }
  });

  test('no change of container leaves a pair the engine cannot write', () {
    final all = [
      for (final codec in _holds.values.expand((c) => c).toSet())
        for (final container in exportContainersOf(_keyOf(codec)))
          for (final sound in [null, 'aac', 'pcm', 'opus'])
            exportFormatKey(_keyOf(codec), container, sound)!,
    ];
    for (final key in all) {
      for (final container in exportContainers) {
        for (final clear in [false, true]) {
          final now = exportInContainer(key, container, clear: clear);
          expect(exportContainerOf(now), container, reason: '$key $container');
          expect(_holds[container], contains(exportFormatName(now)));
          final caps = exportFormatCaps(codec: now);
          expect(caps.video || caps.audio || caps.alpha, isTrue, reason: now);
          if (exportContainersOf(exportCodecOf(key)).contains(container)) {
            expect(exportCodecOf(now), exportCodecOf(key));
          }
        }
      }
    }
    expect(exportInContainer('vp9', 'mov'), 'prores_hq');
    expect(exportInContainer('vp9', 'mov', clear: true), 'prores_4444');
    expect(exportInContainer('prores_hq', 'mp4'), 'h264');
    expect(exportInContainer('hap', 'mkv'), 'h264.mkv.aac');
    expect(exportInContainer('h264.mov.pcm', 'mkv'), 'h264.mkv.pcm');
    expect(exportInContainer('h264.mov.pcm', 'mp4'), 'h264');
    expect(exportInContainer('h264', 'webm'), 'vp9');
    expect(exportInContainer('av1', 'mp4'), 'av1.mp4.aac');
    expect(exportInContainer('av1.mp4.aac', 'webm'), 'av1');
    expect(exportInContainer('av1.mp4.aac', 'mkv'), 'av1.mkv.opus');
    expect(exportInContainer('av1.mp4.aac', 'mov'), 'prores_hq');
    expect(exportInContainer('h264', 'animated'), 'gif');
    expect(exportInContainer('h264', 'sequence'), 'png');
    expect(exportInContainer('h264', 'sound'), 'wav');
  });

  testWidgets('an added codec joins its group, after the usual ones',
      (tester) async {
    final every = [for (final c in exportExtras) c.codec];
    for (final MapEntry(key: container, value: held) in _holds.entries) {
      await show(tester, [exportInContainer('h264', container)], added: every);
      await openBox(tester, 'codec');
      expect(offered(tester), [...held, ...?_extras[container]],
          reason: container);
      expect(rows(tester).length, 32);
      await close(tester);
    }
    expect([for (final c in exportExtras) c.name], [
      'CineForm',
      'DNxHR',
      'FFV1',
      'FLAC',
      'JPEG 2000',
      'MagicYUV',
      'Motion JPEG',
      'MP3',
      'MPEG-2',
      'Ut Video',
    ]);
    expect({for (final c in exportExtras) c.containers},
        {'MOV, MKV', 'Sound only', 'MP4, MOV, MKV'});
    expect([for (final c in exportExtras) if (c.alpha) c.name],
        ['CineForm', 'FFV1', 'JPEG 2000', 'MagicYUV', 'Ut Video']);
    await show(tester, ['h264'], added: ['utvideo', 'dnxhr']);
    await openBox(tester, 'container');
    await type(tester, 'avid');
    await enter(tester);
    expect(keys, ['dnxhr_hqx']);
  });

  testWidgets('a codec nobody added is listed while it is in use',
      (tester) async {
    for (final key in [
      ..._dnxhr,
      'dnxhr_sq.mkv.pcm',
      'ffv1',
      'mpeg2.mov.aac',
      'mp3',
    ]) {
      await show(tester, [key]);
      final name = exportFormatName(key);
      expect(find.text(name), findsOneWidget, reason: key);
      await openBox(tester, 'codec');
      expect(offered(tester),
          [..._holds[exportContainerOf(key)]!, name], reason: key);
      expect(rows(tester).length, 23);
      await tester.tap(find.text(name).last);
      await tester.pumpAndSettle();
      expect(keys, [key], reason: 'picking it again changes nothing');
      await close(tester);
    }
    await show(tester, ['ffv1']);
    await openBox(tester, 'codec');
    await tester.tap(find.text('H.264'));
    await tester.pumpAndSettle();
    expect(keys, ['h264.mkv.aac']);
    await openBox(tester, 'codec');
    expect(offered(tester), _holds['mkv']);
  });

  testWidgets('adding codecs stays in view and is the last row reached',
      (tester) async {
    List<String>? asked;
    await show(tester, ['h264'], onAdd: (terms) => asked = terms, height: 400);
    await openBox(tester, 'codec');
    final foot = find.text('Add codecs…');
    expect(tester.getBottomLeft(foot).dy, lessThan(400));
    expect(tester.getBottomLeft(find.text('M4A')).dy, greaterThan(400));
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pumpAndSettle();
    expect(tester.getBottomLeft(find.text('M4A')).dy,
        lessThan(tester.getTopLeft(foot).dy));
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(asked, isEmpty);
    expect(find.byType(FloatSurface), findsNothing);
    expect(keys, ['h264']);

    await openBox(tester, 'codec');
    await type(tester, 'CineForm');
    expect(find.text('No matches'), findsOneWidget);
    await enter(tester);
    expect(asked, ['cineform']);

    await openBox(tester, 'codec');
    await type(tester, 'hevc');
    await tester.tap(foot);
    await tester.pumpAndSettle();
    expect(asked, ['hevc']);
    expect(keys, ['h264']);
  });

  testWidgets('a codec search stays in the container', (tester) async {
    await show(tester, ['h264']);
    await openBox(tester, 'codec');
    await type(tester, 'prores');
    expect(rows(tester), [for (final p in _proRes) (p, false)]);
    expect(find.text('MOV, MKV'), findsNWidgets(6));
    expect(find.byType(MenuDivider), findsNothing);
    await enter(tester);
    expect(keys, ['h264']);
    for (var i = 0; i < 2; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.pump();
    }
    final lit = FloatSurface.litRow(tester.element(find.byType(MenuRow).first));
    expect(lit!.value, ('prores_lt',), reason: 'the arrows stop on grey rows');
    await enter(tester);
    expect(keys, ['h264']);
    await tester.tap(find.text('ProRes 422 LT'));
    await tester.pumpAndSettle();
    expect(keys, ['h264']);
    await type(tester, 'h265');
    await enter(tester);
    expect(keys, ['hevc']);
  });

  testWidgets('a container search goes straight to the pair', (tester) async {
    for (final (typed, from, lands) in [
      ('prores', 'h264', 'prores_hq'),
      ('hap', 'h264', 'hap'),
      ('hevc mov', 'h264', 'hevc.mov.aac'),
      ('av1', 'h264', 'av1.mp4.aac'),
      ('av1', 'prores_hq', 'av1.mp4.aac'),
      ('av1 webm', 'h264', 'av1'),
      ('mkv', 'h264.mov.pcm', 'h264.mkv.pcm'),
      ('vp9', 'h264.mkv.aac', 'vp9.mkv.opus'),
      ('exr', 'h264', 'exr'),
    ]) {
      await show(tester, [from]);
      await openBox(tester, 'container');
      expect(offered(tester), [
        'MP4',
        'MOV',
        'MKV',
        'WebM',
        'Animated image',
        'Image sequence',
        'Sound only',
      ]);
      expect(find.byType(MenuDivider), findsOneWidget);
      final wide = tester.getSize(find.byType(FloatSurface)).width;
      await type(tester, typed);
      expect(tester.getSize(find.byType(FloatSurface)).width, wide);
      await enter(tester);
      expect(keys, [lands], reason: typed);
    }
  });

  testWidgets('a codec has to fit every file picked', (tester) async {
    await show(tester, ['h264', 'prores_hq.mkv.pcm']);
    expect(find.text('Mixed'), findsNWidgets(2));
    await openBox(tester, 'codec');
    expect(offered(tester), ['H.264', 'HEVC', 'AV1']);
    await tester.tap(find.text('HEVC'));
    await tester.pumpAndSettle();
    expect(keys, ['hevc', 'hevc.mkv.aac']);
    await openBox(tester, 'container');
    await tester.tap(find.text('MOV'));
    await tester.pumpAndSettle();
    expect(keys, ['hevc.mov.aac', 'hevc.mov.aac']);
    expect(find.text('Mixed'), findsNothing);
  });

  testWidgets('each row is read out whole', (tester) async {
    final semantics = tester.ensureSemantics();
    await show(tester, ['h264']);
    await openBox(tester, 'codec');
    final hap = tester.getSemantics(find.text('HAP Alpha'));
    expect(hap.label, 'HAP Alpha, needs MOV, keeps transparency, 624 MB');
    expect(hap.flagsCollection.isEnabled, Tristate.isFalse);
    final vp9 = tester.getSemantics(find.text('VP9'));
    expect(vp9.label, startsWith('VP9, needs WebM or MKV'));
    final hevc = tester.getSemantics(find.text('HEVC'));
    expect(hevc.label, 'HEVC, 624 MB');
    expect(hevc.getSemanticsData().hasAction(SemanticsAction.tap), isTrue);
    semantics.dispose();
  });
}

String _keyOf(String name) => switch (name) {
      'H.264' => 'h264',
      'HEVC' => 'hevc',
      'ProRes 422 Proxy' => 'prores_proxy',
      'ProRes 422 LT' => 'prores_lt',
      'ProRes 422' => 'prores_422',
      'ProRes 422 HQ' => 'prores_hq',
      'ProRes 4444' => 'prores_4444',
      'ProRes 4444 XQ' => 'prores_4444xq',
      'HAP' => 'hap',
      'HAP Alpha' => 'hap_alpha',
      'HAP Q' => 'hap_q',
      'Animation' => 'qtrle',
      'WebP lossless' => 'webp_lossless',
      'OpenEXR' => 'exr',
      _ => name.toLowerCase(),
    };
