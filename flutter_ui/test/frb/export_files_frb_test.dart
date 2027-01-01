import 'dart:io' show Directory, File, FileSystemException, sleep;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/panels_frb.dart';
import 'package:lumit_flutter/shell/export_controls.dart';
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/shell/export_files.dart';
import 'package:lumit_flutter/shell/export_queue_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show trimCompAction;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/files.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeRational;
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeSpan;
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/export_plan.dart';
import 'package:lumit_flutter/state/export_session.dart';
import 'package:lumit_flutter/state/preset_export.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'export_harness.dart';
import 'frb_test_support.dart';
import 'test_signal.dart';

void _clear(Directory folder) {
  for (var tries = 0;; tries++) {
    try {
      return folder.deleteSync(recursive: true);
    } on FileSystemException {
      if (tries == 40) rethrow;
      sleep(const Duration(milliseconds: 50));
    }
  }
}

void main() {
  setUpAll(() async {
    initTestSignals();
    await initEngineForTests();
  });
  tearDownAll(removeTestSignals);

  late LumitState state;
  late LumitUiState ui;
  late CompositionReference comp;
  late FootageReference tone;
  late Directory folder;

  late BridgeExportDefaults borrowed;
  setUp(() => borrowed = exportDefaultsGet());
  tearDown(() => exportDefaultsSet(defaults: borrowed));

  ExportList list() => ui.exportSession.listOf(comp);

  List<String> names([ExportFile? of]) => [
        for (final file in of == null ? list().files : [of])
          for (final path in file.lands) path.split(RegExp(r'[/\\]')).last,
      ];

  List<BridgeExportQueueItem> rows() => exportQueueList()
      .where((item) => item.path.startsWith(folder.path))
      .toList();

  Future<void> shown(WidgetTester tester) async {
    for (var i = 0; i < 2; i++) {
      await tester.pump();
      await settleFrb(tester, until: () => ui.exportSession.settled);
      await tester.pump(const Duration(milliseconds: 300));
    }
  }

  Future<void> tap(WidgetTester tester, String key) async {
    await tester.tap(find.byKey(ValueKey(key)));
    await tester.pumpAndSettle();
    await shown(tester);
  }

  void focusRow(WidgetTester tester, int row) => Focus.of(tester.element(find
          .descendant(
              of: find.byKey(ValueKey('export-file-$row')),
              matching: find.byType(Text))
          .first))
      .requestFocus();

  Future<void> add(WidgetTester tester, String kind) async {
    await tap(tester, 'export-add-file');
    final row = find.descendant(
        of: find.byType(MenuRow), matching: find.text(kind));
    await tester.ensureVisible(row);
    await tester.pumpAndSettle();
    await tester.tap(row);
    await tester.pumpAndSettle();
    await shown(tester);
  }

  Future<void> rename(WidgetTester tester, int at, String to) async {
    await tap(tester, 'export-file-more-$at');
    await tap(tester, 'export-file-rename');
    await tester.enterText(find.byKey(const ValueKey('export-file-name')), to);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await shown(tester);
  }

  Future<void> open(WidgetTester tester,
      {Size size = const Size(1000, 900)}) async {
    folder = Directory.systemTemp.createTempSync('lumit-files-');
    addTearDown(() => _clear(folder));
    exportDefaultsSet(
      defaults: BridgeExportDefaults(
        preset: 'Master',
        changed: false,
        filenameTemplate: '',
        destination: exportDestinationFolder,
        folder: folder.path,
      ),
    );
    final p = freshProject();
    state = p.state;
    ui = p.uiState;
    comp = state.project!.newComposition(name: 'Titles');
    comp.addSolidLayer();
    tone = state.project!.importFootage(path: toneWavFile());
    comp.addFootageLayer(footage: tone);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
    ui.setSelectedComp(comp);
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      state: state,
      uiState: ui,
      size: size,
      child: Row(children: [
        const Expanded(child: ExportSettingsPanel()),
        if (size.width > 500) const Expanded(child: ExportQueuePanel()),
      ]),
    ));
    await shown(tester);
  }

  void check(String name, Future<void> Function(WidgetTester tester) body,
          {Size size = const Size(1000, 900),
          TestVariant<Object?> variant = const DefaultTestVariant()}) =>
      testWidgets(name, variant: variant, (tester) async {
        await open(tester, size: size);
        try {
          await body(tester);
        } finally {
          for (final row in rows()) {
            exportQueueCancel(id: row.id);
            exportQueueRemove(id: row.id);
          }
          ui.exportSession.observeQueue(const []);
          ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
          await tester.pumpWidget(const SizedBox());
          await settleFrb(tester);
        }
      });

  group('Files of an export', () {
    check('a closed Export panel no longer hears the keyboard', (tester) async {
      await tester.pumpWidget(const SizedBox());
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      final heard = await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      expect(heard, isFalse);
    });

    List<String> codecsListed(WidgetTester tester) => [
          for (final row in tester.widgetList<BareDropdown<String>>(
              find.byKey(const ValueKey('export-codec'))))
            for (final codec in row.options) exportFormatName(codec),
        ];

    check('a codec added in Settings is listed at once', (tester) async {
      expect(codecsListed(tester), hasLength(22));
      ui.workspace.setCodecAdded('dnxhr', true);
      await shown(tester);
      expect(codecsListed(tester).where((name) => name == 'DNxHR'), hasLength(1));
      tester
          .widget<BareDropdown<String>>(
              find.byKey(const ValueKey('export-codec')))
          .foot!
          .$2(const ['mjpeg']);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('settings-codec-mjpeg')));
      await tester.pumpAndSettle();
      expect(ui.workspace.addedCodecs, ['dnxhr', 'mjpeg']);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(codecsListed(tester), contains('Motion JPEG'));
      ui.workspace.clearAddedCodecs();
    });

    check('DNxHR has a quality to choose, and stays listed while it is used',
        (tester) async {
      exportOpenSections.add(ExportSection.picture);
      addTearDown(() => exportOpenSections.remove(ExportSection.picture));
      await rename(tester, 0, 'Titles.mov');
      ui.workspace.setCodecAdded('dnxhr', true);
      await shown(tester);
      tester
          .widget<BareDropdown<String>>(
              find.byKey(const ValueKey('export-codec')))
          .onChanged!('dnxhr_hqx');
      await shown(tester);
      expect(names(), ['Titles.mov']);
      ui.workspace.clearAddedCodecs();
      await shown(tester);
      expect(codecsListed(tester).first, 'H.264');
      expect(codecsListed(tester), contains('DNxHR'));

      await tester.ensureVisible(find.byKey(const ValueKey('export-dnxhr_sq')));
      await tap(tester, 'export-dnxhr_sq');
      expect(list().files.single.format, 'dnxhr_sq');
      expect(list().open.draft!.spec.depth, 8);
      await tap(tester, 'export-dnxhr_444');
      expect(list().files.single.format, 'dnxhr_444');
      tester
          .widget<BareDropdown<String>>(
              find.byKey(const ValueKey('export-codec')))
          .onChanged!('prores_hq');
      await shown(tester);
      expect(codecsListed(tester), isNot(contains('DNxHR')));
    });

    check('a typed ending picks a sound codec once it has been added',
        (tester) async {
      await add(tester, 'Sound only');
      await rename(tester, 1, 'Song.flac');
      expect(names().last, 'Song.flac.wav');
      ui.workspace.setCodecAdded('flac', true);
      await rename(tester, 1, 'Song.flac');
      expect(names().last, 'Song.flac');
      ui.workspace.clearAddedCodecs();
    });

    check('files are added, named and taken away', (tester) async {
      expect(names(), ['Titles.mp4']);

      ui.scrubTo(30);
      await add(tester, l10n.exportStillAtPlayhead);
      expect(names(), hasLength(2));
      expect(names().last, matches(RegExp(r'^Titles - [\d.]+\.png$')));
      final still = list().open.draft!.spec;
      expect((still.rangeStartFrame, still.rangeEndFrame), (30, 31));

      await rename(tester, 1, 'Cover');
      expect(names().last, startsWith('Cover - '));
      await rename(tester, 0, '{comp} {size}');
      expect(names().first, 'Titles 1920x1080.mp4');
      await rename(tester, 0, 'Titles.webm');
      expect(names().first, 'Titles.webm');
      expect(list().files.first.format, 'vp9');

      await add(tester, 'Sound only');
      expect(names().last, 'Titles.wav');
      await tap(tester, 'export-file-more-2');
      await tap(tester, 'export-file-duplicate');
      expect(names().skip(2), ['Titles.wav', 'Titles_2.wav']);

      await tap(tester, 'export-file-more-3');
      await tap(tester, 'export-file-remove');
      expect(names(), hasLength(3));
      for (final _ in [1, 2, 3]) {
        await tap(tester, 'export-file-more-0');
        await tap(tester, 'export-file-remove');
      }
      expect(names(), ['Titles.wav']);
      await tester.tapAt(const Offset(1, 1));
      await tester.pumpAndSettle();
    });

    check('a brace typed over the whole name offers the words', (tester) async {
      await tap(tester, 'export-file-more-0');
      await tap(tester, 'export-file-rename');
      await tester.enterText(
          find.byKey(const ValueKey('export-file-name')), '{');
      await tester.pumpAndSettle();
      await tester.tap(find.text('{size}'));
      await tester.pumpAndSettle();
      final field = find.descendant(
          of: find.byKey(const ValueKey('export-file-name')),
          matching: find.byType(EditableText));
      expect(tester.widget<EditableText>(field).controller.selection,
          const TextSelection.collapsed(offset: 6),
          reason: 'the next letter goes after the word');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await shown(tester);
      expect(names().first, '1920x1080.mp4');
    }, variant: TargetPlatformVariant.only(TargetPlatform.windows));

    check('a file to add is found by typing', (tester) async {
      await tap(tester, 'export-add-file');
      expect(find.text(l10n.exportNoBuses), findsOneWidget);
      tester.testTextInput.enterText('tiktok');
      await tester.pumpAndSettle();
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      await shown(tester);
      expect(names(), ['Titles.mp4', 'Titles Vertical.mp4']);
      expect(list().open.draft!.spec.height, 1920);
    });

    check('each file has its own format and shares the rest', (tester) async {
      await add(tester, 'Sound only');
      expect(list().open.format, 'wav');
      await tap(tester, 'export-make-a-noise');
      expect(list().files.map((f) => f.draft!.spec.makeANoise), [true, true]);

      await tester.tap(find.byKey(const ValueKey('export-file-0')));
      await shown(tester);
      expect(list().open, list().files.first);
      expect(list().open.format, isNot('wav'));
      expect(
          tester
              .widget<HouseCheckbox>(
                  find.byKey(const ValueKey('export-make-a-noise')))
              .value,
          isTrue);
      expect(find.byKey(const ValueKey('export-path')), findsNothing);
    });

    check('two videos are compared, and nothing else is', (tester) async {
      await add(tester, 'Master');
      ui.scrubTo(10);
      await add(tester, l10n.exportStillAtPlayhead);
      final [first, second, _] = list().files;
      final session = ui.exportSession;
      Future<void> join(int at) async {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tap(tester, 'export-file-$at');
        await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      }

      await tap(tester, 'export-file-0');
      expect(session.shownBeside, isNull);
      await join(1);
      expect((list().open, session.pair?.$2), (first, second));
      final sampled = session.shownBeside!.sample(10, false)!;
      expect(sampled.codec, second.format);
      expect(sampled.rangeEndFrame, 11);
      await join(1);
      expect(session.pair, isNull);
      await join(2);
      expect((list().open, session.pair), (list().files[2], null));

      await tap(tester, 'export-file-0');
      focusRow(tester, 0);
      await shown(tester);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      expect((list().open, session.pair?.$2), (first, second));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      expect(session.pair, isNull);
      await join(1);
      await tap(tester, 'export-file-1');
      expect((list().open, session.pair), (second, null));
      await tap(tester, 'export-file-0');
      await join(1);
      focusRow(tester, 1);
      await shown(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await shown(tester);
      expect(session.beside.value, isNull);
    });

    check('each region is a file of its own', (tester) async {
      BridgeMarker region(String label, int from, int frames) => BridgeMarker(
          id: UuidValue.fromString(const Uuid().v4()),
          time: comp.timeOfFrame(frame: from),
          label: label,
          durationFrames: frames,
          isBeat: false);
      comp.setMarkers(markers: [region('Intro', 0, 24), region('A/B', 40, 24)]);
      state.notifyDocumentChanged();
      await shown(tester);
      await tap(tester, 'export-span');
      await tap(tester, 'export-span-regions');
      expect(names(), ['Titles - Intro.mp4', 'Titles - A_B.mp4']);
      expect(list().count, 2);

      await tap(tester, 'export-add-to-queue');
      expect(rows().map((r) => (r.rangeStartFrame, r.rangeEndFrame)),
          [(0, 24), (40, 64)]);
    });

    check('two compositions go out together', (tester) async {
      final other = state.project!.newComposition(name: 'Teaser');
      state.notifyDocumentChanged();
      await shown(tester);
      await tap(tester, 'export-add-comp');
      await tap(tester, 'export-comp-${other.internalid}');
      expect(ui.selectedComp, other);
      expect(names(), ['Titles.mp4', 'Teaser.mp4']);
      expect(find.byKey(ValueKey('export-group-${comp.internalid}')),
          findsOneWidget);

      await tap(tester, 'export-group-${comp.internalid}');
      expect(ui.selectedComp, comp);
      expect(list().groups, hasLength(2));

      await tap(tester, 'export-add-to-queue');
      expect(rows().map((r) => r.compName), ['Titles', 'Teaser']);
    });

    check('a sent file is only sent again once it has changed', (tester) async {
      await add(tester, 'Sound only');
      await tap(tester, 'export-add-to-queue');
      expect(rows().fold(0, (sum, r) => sum + 1 + r.also.length), 2);
      ExportStanding? standing(ExportFile file) =>
          list().standing(file, exportQueueList());
      expect(list().files.map(standing),
          everyElement(ExportStanding.waiting));
      expect(find.byKey(const ValueKey('export-add-to-queue')), findsNothing);
      expect(find.byKey(const ValueKey('export-start-queue')), findsOneWidget);

      await rename(tester, 1, 'Sound');
      expect(list().files.map(standing), [ExportStanding.waiting, null]);
      await tap(tester, 'export-add-to-queue');
      expect(rows().last.path, endsWith('Sound.wav'));

      final again = ExportList.of(comp, state, folder: '');
      addTearDown(again.dispose);
      expect(again.folder, folder.path);
      expect(again.files.map((f) => f.format),
          list().files.map((f) => f.format));
      expect(again.files.last.name, 'Sound');
    });

    check('adding a file leaves the one already sent alone', (tester) async {
      await tap(tester, 'export-add-to-queue');
      expect(rows(), hasLength(1));
      await add(tester, l10n.exportStillAtPlayhead);
      expect(names().first, 'Titles.mp4');
      await tap(tester, 'export-add-to-queue');
      expect(rows().map((r) => r.codec), ['hevc', 'png_still']);
    });

    check('the next composition opens on what the list last exported',
        (tester) async {
      exportDefaultsSet(
        defaults: BridgeExportDefaults(
          preset: '',
          changed: false,
          filenameTemplate: '',
          destination: exportDestinationFolder,
          folder: folder.path,
        ),
      );
      final next = state.project!.newComposition(name: 'Next');
      next.addFootageLayer(footage: tone);
      Future<void> opensOn(String preset) async {
        await settleFrb(tester,
            until: () => next.exportOpening()?.spec.preset == preset);
        expect(next.exportOpening()?.spec.preset, preset);
      }

      await add(tester, 'GIF');
      await add(tester, 'Sound only');
      await tester.tap(find.byKey(const ValueKey('export-file-1')));
      await shown(tester);
      await tap(tester, 'export-add-to-queue');
      await opensOn('GIF');

      await tester.runAsync(
          () => rememberPreset(next, presetFor(next, 'YouTube')!));
      await add(tester, l10n.exportStillAtPlayhead);
      await tap(tester, 'export-add-to-queue');
      await opensOn('YouTube');

      final context = tester.element(find.byType(ExportFiles));
      await tester.runAsync(() => exportAgain(context, comp));
      await opensOn('Master');
    });

    check('a file taken out of the queue can be sent again', (tester) async {
      ExportStanding? standing() =>
          list().standing(list().open, exportQueueList());
      for (final _ in [1, 2]) {
        await tap(tester, 'export-add-to-queue');
        expect(names(), ['Titles.mp4']);
        expect(standing(), ExportStanding.waiting);
        exportQueueRemove(id: rows().single.id);
        ui.exportSession.refresh();
        await shown(tester);
        expect(standing(), isNull);
      }
    });

    check('Overwrite never puts one file of the list over another',
        (tester) async {
      list().overwrite(list().open, true);
      await add(tester, 'Master');
      await rename(tester, 1, 'Titles');
      expect(names(), ['Titles.mp4', 'Titles_2.mp4']);
      await tap(tester, 'export-add-to-queue');
      await tester.tap(find.byKey(const ValueKey('export-file-1')));
      await shown(tester);
      await tap(tester, 'export-make-a-noise');
      expect(names(), ['Titles_3.mp4', 'Titles_4.mp4']);
      for (final row in rows()) {
        exportQueueRemove(id: row.id);
      }
      ui.exportSession.refresh();
      await shown(tester);
      expect(names(), ['Titles.mp4', 'Titles_2.mp4']);
    });

    check('videos sharing a render each get a captions file', (tester) async {
      ExportFile file(String codec) => ExportFile(draft: (
            spec: plainSpec(
                codec: codec, end: 10, captions: BridgeCaptionsOut.srt),
            base: null,
            path: null,
            over: null,
            span: ExportSpan.custom,
            range: (0, 10),
            divisor: 1,
            on: '',
            stays: false,
          ));
      final two = ExportList([
        ExportGroup(comp, [file('h264'), file('prores_hq')])
      ], app: state, folder: folder.path);
      addTearDown(two.dispose);
      final jobs = (await tester.runAsync(() => two.jobsFor(two.files)))!;
      expect(jobs.map((job) => job.path.split(RegExp(r'[/\\]')).last),
          ['Titles.mp4', 'Titles_2.srt']);
      expect(jobs.first.spec.also.single.suffix, '_2');
      expect(jobs.last.files, [two.files.last]);
    });

    check('files of different sizes share a render', (tester) async {
      ExportFile file(BridgeExportSpec spec) => ExportFile(draft: (
            spec: spec,
            base: null,
            path: null,
            over: null,
            span: ExportSpan.custom,
            range: (0, 10),
            divisor: 1,
            on: '',
            stays: false,
          ));
      final full = plainSpec(codec: 'h264', end: 10);
      final two = ExportList([
        ExportGroup(comp, [
          file(full),
          file(exportSpecElsewhere(spec: full, width: 640, height: 360)),
        ])
      ], app: state, folder: folder.path);
      addTearDown(two.dispose);
      final jobs = (await tester.runAsync(() => two.jobsFor(two.files)))!;
      expect(jobs.single.files, two.files);
      final other = jobs.single.spec.also.single;
      expect((other.suffix, other.spec?.width, other.spec?.height),
          ('_2', 640, 360));
    });

    check('Fill takes the black bars out of one file', (tester) async {
      await add(tester, 'Master');
      final [wide, tall] = list().files;
      Finder key(String id) => find.byKey(ValueKey(id));
      await tap(tester, 'export-file-0');
      expect(key('export-check-bars'), findsNothing);
      final draft = tall.draft!;
      list().take(tall, (
        spec: exportSpecElsewhere(spec: draft.spec, width: 360, height: 640),
        base: draft.base,
        path: draft.path,
        over: draft.over,
        span: draft.span,
        range: draft.range,
        divisor: 1,
        on: draft.on,
        stays: draft.stays,
      ));
      await tap(tester, 'export-file-1');
      expect(key('export-check-bars'), findsOneWidget);
      double shape(int row) => tester
          .widget<AspectRatio>(find.descendant(
              of: key('export-file-$row'), matching: find.byType(AspectRatio)))
          .aspectRatio;
      expect(shape(0), closeTo(16 / 9, 0.01));
      expect(shape(1), closeTo(9 / 16, 0.01));
      await tap(tester, 'export-check-fix-bars');
      expect(key('export-check-bars'), findsNothing);
      expect((wide.draft!.spec.fill, tall.draft!.spec.fill), (false, true));

      await tap(tester, 'export-group-picture');
      await tester.ensureVisible(key('export-shape-fit'));
      await tap(tester, 'export-shape-fit');
      expect(key('export-check-bars'), findsOneWidget);
      expect(tall.draft!.spec.fill, isFalse);
      await tester.ensureVisible(key('export-resize'));
      await tap(tester, 'export-resize');
      expect(key('export-shape-fit'), findsNothing);
      expect(key('export-check-bars'), findsNothing);
    });

    check('files that share a render are timed together', (tester) async {
      await add(tester, 'Master');
      final jobs = (await tester.runAsync(() => list().jobsFor(list().files)))!;
      expect(jobs.single.files, list().files);
      await settleFrb(tester,
          maxRounds: 1500, until: () => list().seconds != null);
      final known = comp.exportForecastKnown(spec: jobs.single.spec);
      expect(list().seconds, known?.seconds);
    });

    check('a file is held to a size and a low bit rate offers a smaller one',
        (tester) async {
      await add(tester, 'Master');
      final file = list().files.first;
      Finder key(String id) => find.byKey(ValueKey(id));
      await tap(tester, 'export-file-0');
      await tap(tester, 'export-group-picture');
      BridgeExportSpec spec() => file.draft!.spec;
      Future<void> type(String id, num to) async {
        tester.widget<DragValueField>(key(id)).onChanged(to);
        await tester.pumpAndSettle();
        await shown(tester);
      }

      await tester.ensureVisible(key('export-bitrate-max'));
      await tap(tester, 'export-bitrate-max');
      expect((spec().maxBytes, spec().bitrateAuto), (10000000, true));
      expect(key('export-bitrate-encoding'), findsNothing);
      await type('export-max-size', 500);
      expect(key('export-check-low'), findsNothing);
      await type('export-max-size', 0.5);
      expect(spec().maxBytes, 500000);
      expect(key('export-check-low'), findsOneWidget);
      await tap(tester, 'export-check-fix-low');
      expect((spec().width, spec().height, spec().maxBytes), (640, 360, 500000));

      for (final (ending, codec) in [
        ('gif', 'gif'),
        ('mov', 'prores_hq'),
        ('mp4', 'h264'),
      ]) {
        ui.exportSession.page!.ending(ending);
        await shown(tester);
        expect((spec().codec, spec().maxBytes), (codec, 500000));
        expect(key('export-max-size'),
            codec == 'h264' ? findsOneWidget : findsNothing);
      }

      await tester.ensureVisible(key('export-bitrate-custom'));
      await tap(tester, 'export-bitrate-custom');
      await type('export-bitrate', 0.4);
      expect((spec().bitrateMbps, spec().maxBytes, spec().bitrateAuto),
          (0.4, 0, false));
      await type('export-bitrate', 8);
      for (var i = 0; i < 100 && file.seconds == null; i++) {
        await shown(tester);
      }
      expect(file.seconds, isNotNull);
      if (file.bytes case final bytes?) {
        final size = fileSize(bytes);
        expect(find.text(file.under ? 'Under $size' : size), findsWidgets);
      }
      await tap(tester, 'export-bitrate-auto');
      expect(key('export-check-low'), findsNothing);
      expect(key('export-bitrate-encoding'), findsOneWidget);
    });

    check('a composition brings its own files and comes back with undo',
        (tester) async {
      final other = state.project!.newComposition(name: 'Teaser');
      other.setLoudnessTarget(
          target: const BridgeLoudnessTarget(lufs: -14, truePeakDb: -1));
      final third = state.project!.newComposition(name: 'End card');
      third.setLoudnessTarget(
          target: const BridgeLoudnessTarget(lufs: -23, truePeakDb: -2));
      state.notifyDocumentChanged();
      ui.setSelectedComp(other);
      await shown(tester);
      final own = ui.exportSession.listOf(other);
      own.rename(own.open, 'Short cut');
      ui.setSelectedComp(comp);
      await shown(tester);

      final both = list();
      ui.exportSession.addComp(both, other);
      await shown(tester);
      expect(both.open.draft!.spec.loudness?.lufs, -14);
      ui.exportSession.addComp(both, third);
      await shown(tester);
      expect(both.open.draft!.spec.loudness?.lufs, -23);
      expect(names(), ['Titles.mp4', 'Short cut.mp4', 'End card.mp4']);

      ui.exportSession.show(comp);
      await shown(tester);
      ItemReference.composition(other).delete();
      state.notifyDocumentChanged();
      await shown(tester);
      expect(names(), ['Titles.mp4', 'End card.mp4']);
      state.project!.undo();
      state.notifyDocumentChanged();
      await shown(tester);
      expect(names(), ['Titles.mp4', 'Short cut.mp4', 'End card.mp4']);
    });

    check('a file already there gets the next number', (tester) async {
      File('${folder.path}/Titles.mp4').writeAsStringSync('finished');
      list().changed();
      await shown(tester);
      expect(names(), ['Titles_2.mp4']);
      await tap(tester, 'export-check-fix-there');
      expect(names(), ['Titles.mp4']);
      expect(File('${folder.path}/Titles.mp4').readAsStringSync(), 'finished');
    });

    check('the keys move, name and take away files', (tester) async {
      await add(tester, 'Sound only');
      focusRow(tester, 1);
      await shown(tester);
      Future<void> press(LogicalKeyboardKey key) async {
        await tester.sendKeyEvent(key);
        await shown(tester);
      }

      await press(LogicalKeyboardKey.arrowUp);
      expect(list().open, list().files.first);
      await press(LogicalKeyboardKey.arrowDown);
      expect(list().open, list().files.last);
      await press(LogicalKeyboardKey.f2);
      expect(find.byKey(const ValueKey('export-file-name')), findsOneWidget);
      await press(LogicalKeyboardKey.escape);
      expect(find.byKey(const ValueKey('export-file-name')), findsNothing);
      focusRow(tester, 1);
      await shown(tester);
      await press(LogicalKeyboardKey.delete);
      expect(names(), ['Titles.mp4']);
    });

    check('a narrow panel holds four files', (tester) async {
      for (final kind in [l10n.exportStillAtPlayhead, 'Sound only', 'Sound only']) {
        await add(tester, kind);
      }
      expect(find.byType(ExportFiles), findsOneWidget);
      expect(find.byKey(const ValueKey('export-start')).hitTestable(),
          findsOneWidget);
      tester.view.physicalSize = const Size(400, 900);
      await shown(tester);
      expect(find.byType(ExportFiles), findsOneWidget);
      expect(tester.takeException(), isNull);
    }, size: const Size(400, 370));

    check('Command and Return export, and Export again repeats it all',
        (tester) async {
      await add(tester, 'Sound only');
      final context = tester.element(find.byType(ExportFiles));
      for (final down in [true, false]) {
        await (down ? tester.sendKeyDownEvent : tester.sendKeyUpEvent)(
            LogicalKeyboardKey.metaLeft);
        if (down) await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      }
      await shown(tester);
      final first = rows();
      expect(first, isNotEmpty);
      expect(first.map((r) => r.state),
          everyElement(isNot(isA<BridgeExportQueueState_Failed>())));
      await tester.runAsync(() => exportAgain(context, comp));
      await shown(tester);
      final again = rows();
      expect(again, hasLength(first.length * 2));
      expect(again.map((r) => r.path).toSet(), hasLength(again.length));
      expect(state.notice.value?.error ?? false, isFalse);
    });

    check('a range keeps its pictures when its composition is trimmed',
        (tester) async {
      BridgeRational at(int frame) => comp.timeOfFrame(frame: frame);
      comp.setStartTimecode(start: at(40));
      state.notifyDocumentChanged();
      final page = ui.exportSession.page!;
      page.turnTo(ExportSpan.custom);
      page.take(150, 250);
      await shown(tester);
      await tap(tester, 'export-group-time');
      String field(String end) => '${tester.widget<DragValueField>(
              find.byKey(ValueKey('export-range-$end'))).value.toInt()}';
      (String, String) numbers() => (field('start'), field('end'));
      (int, int) sent() {
        final spec = list().open.draft!.spec;
        return (spec.rangeStartFrame, spec.rangeEndFrame);
      }

      expect((numbers(), sent()), (('190', '289'), (150, 250)));
      list().keepLast(list().files);

      final queued = comp.queueExport(
          spec: list().open.draft!.spec,
          path: '${folder.path}/queued.mp4',
          start: false);
      addTearDown(() => exportQueueRemove(id: queued));
      BridgeExportQueueItem row() =>
          exportQueueList().singleWhere((r) => r.id == queued);

      Future<void> trim(int start, int end) async {
        comp.setWorkArea(
            span: BridgeSpan(
                inPoint: at(start), outPoint: at(end), startOffset: at(0)));
        trimCompAction(state, ui, comp)!();
        await shown(tester);
      }

      await trim(100, 400);
      expect((numbers(), sent()), (('190', '289'), (50, 150)));
      expect(ExportList.of(comp, state, folder: '').group.range, (50, 150));
      expect((row().rangeStartFrame, row().rangeEndFrame), (150, 250));
      expect(ui.exportSession.rangeOf(row()), (50, 150));

      await trim(0, 100);
      expect((numbers(), sent()), (('190', '239'), (50, 100)));
      expect(comp.updateExportSnapshot(id: queued), isTrue);
      expect((row().rangeStartFrame, row().rangeEndFrame), (50, 100));

      for (var i = 0; i < 4; i++) {
        state.project!.undo();
      }
      state.notifyDocumentChanged();
      await shown(tester);
      expect((numbers(), sent()), (('190', '289'), (150, 250)));
    });

    check('a finished export leaves the Viewer its controls', (tester) async {
      comp.queueExport(
          spec: plainSpec(end: 3),
          path: '${folder.path}/Titles.mp4',
          start: true);
      ui.exportSession.refresh();
      for (var i = 0; i < 500; i++) {
        if (ui.exportSession.delivery.finished.isNotEmpty) break;
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 20)));
        ui.exportSession.refresh();
      }
      expect(ui.exportSession.delivery.finished, hasLength(1));
      const small = Size(220, 262);
      tester.view.physicalSize = small;
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(hostPanel(
        state: state,
        uiState: ui,
        size: small,
        shape: ThemeShape.lantern,
        child: Builder(
            builder: (context) => buildPanelBodyFrb(context, Panel.viewer.pane())),
      ));
      await shown(tester);
      expect(find.byType(ExportControls), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }, skip: !engineAvailable);
}
