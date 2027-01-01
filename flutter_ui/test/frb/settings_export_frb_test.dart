// Export defaults: the store, the dialog that opens on it, and the
// Settings page that sets it — the last of the drawn-but-unbuilt pages.
//
// The store is a real file in the application's data area, which is what makes
// it a *default* rather than a session's memory. That also means these tests
// write over the machine's own answers, so each one puts back whatever it found
// before it ran.

import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/rendering.dart' show RenderParagraph;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/caption_styles.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart' show SegmentOption;
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/shell/export_presets.dart';
import 'export_harness.dart';
import 'package:lumit_flutter/shell/settings_window_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/opens.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeSpan;
import 'package:lumit_flutter/src/rust/lib.dart';
import 'package:lumit_flutter/state/preset_export.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

const BridgeExportDefaults nothingSaid = BridgeExportDefaults(
  preset: '',
  changed: false,
  filenameTemplate: '',
  destination: exportDestinationAsk,
  folder: '',
);

void main() {
  setUpAll(initEngineForTests);
  // The rows these tests reach live inside the Export window's folds.
  setUp(() => exportOpenSections.addAll(ExportSection.values));

  late BridgeExportDefaults borrowed;
  setUp(() => borrowed = exportDefaultsGet());
  tearDown(() => exportDefaultsSet(defaults: borrowed));

  String face(WidgetTester tester, String key) => tester
      .widget<Text>(find
          .descendant(
            of: find.byKey(ValueKey<String>(key)),
            matching: find.byType(Text),
          )
          .first)
      .data!;

  group('Export dialog seeding (frb)', () {
    Future<CompositionReference> open(WidgetTester tester,
        {Future<String?> Function()? picker}) async {
      tester.view.physicalSize = const Size(1200, 1000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Opening titles');
      comp.addAdjustmentLayer();
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('open-export'),
            onPressed: () => showExportDialogFrb(
                context: context, comp: comp, picker: picker),
            child: const Text('Open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1200, 1000),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('open-export')));
      await tester.pumpAndSettle();
      return comp;
    }

    testWidgets('the dialog opens on the preset the store names',
        (tester) async {
      exportDefaultsSet(
        defaults: const BridgeExportDefaults(
          preset: 'YouTube 4K60',
          changed: false,
          filenameTemplate: '',
          destination: exportDestinationAsk,
          folder: '',
        ),
      );

      await open(tester);

      expect(face(tester, 'export-preset'), 'YouTube 4K60',
          reason: 'an old name still opens');
      await tester.tap(find.byKey(const ValueKey('export-preset')));
      await tester.pumpAndSettle();
      expect(find.text(l10n.exportPresetsOlder), findsOneWidget);
      await tester.tap(find.text('GIF'));
      await tester.pumpAndSettle();
      expect(face(tester, 'export-preset'), 'GIF');
      expect(face(tester, 'export-container'), 'Animated image');
      expect(face(tester, 'export-codec'), 'GIF');
    });

    testWidgets('the preset reads Custom while the settings differ from it',
        (tester) async {
      exportDefaultsSet(defaults: nothingSaid);
      await open(tester);
      BareDropdown<String> box(String key) =>
          tester.widget(find.byKey(ValueKey(key)));
      Future<void> pick(String key, String value) async {
        box(key).onChanged!(value);
        await tester.pumpAndSettle();
      }

      await pick('export-preset', 'ProRes 422 HQ');
      expect(face(tester, 'export-preset'), 'ProRes 422 HQ');
      final codec = box('export-codec').value;
      await pick('export-codec', 'prores_422');
      expect(face(tester, 'export-preset'), l10n.custom);
      await pick('export-codec', codec);
      expect(face(tester, 'export-preset'), 'ProRes 422 HQ');
      await pick('export-codec', 'prores_422');
      await pick('export-preset', 'ProRes 422 HQ');
      expect(face(tester, 'export-preset'), 'ProRes 422 HQ');
      expect(box('export-codec').value, codec);
    });

    testWidgets('it opens on what was last queued', (tester) async {
      exportDefaultsSet(defaults: nothingSaid);
      final folder = Directory.systemTemp.createTempSync('lumit-export-');
      addTearDown(() => folder.deleteSync(recursive: true));
      addTearDown(() {
        for (final item in exportQueueList()) {
          exportQueueRemove(id: item.id);
        }
      });
      Future<void> press(Finder at) async {
        await tester.ensureVisible(at);
        await tester.tap(at);
        await tester.pumpAndSettle();
      }

      Future<void> queueWith(String preset, {bool changed = false}) async {
        final comp =
            await open(tester, picker: () async => '${folder.path}/film');
        await press(find.byKey(const ValueKey('export-preset')));
        await press(find.text(preset).last);
        if (changed) {
          await press(find.byKey(const ValueKey('export-bitrate-custom')));
        }
        await press(find.byKey(const ValueKey('export-add-to-queue')));
        final kept = changed ? '' : preset;
        await settleFrb(tester,
            until: () => comp.exportOpening()!.spec.preset == kept);
        await open(tester);
      }

      for (final preset in exportPresetList()) {
        if (preset.soundOnly || preset.group == BridgePresetGroup.live) {
          continue;
        }
        await queueWith(preset.name);
        expect(face(tester, 'export-preset'), preset.name);
        await press(find.byKey(const ValueKey('export-close')));
      }
      await queueWith('YouTube 4K', changed: true);
      expect(face(tester, 'export-preset'), l10n.custom);
      expect(
          tester
              .widget<SegmentOption>(
                  find.byKey(const ValueKey('export-bitrate-custom')))
              .active,
          isTrue);
    });

    test('Sound only is greyed for a composition with no sound', () {
      final comp = freshProject().state.project!.newComposition(name: 'Mute');
      comp.addAdjustmentLayer();
      final reason = exportPresetList(comp: comp).reason;
      expect(reason('Sound only'), l10n.exportPresetNoSound);
      expect(reason('YouTube'), isNull);
      expect(exportPresetList().reason('Sound only'), isNull);
    });

    testWidgets('a preset saved at Half opens again as itself',
        (tester) async {
      exportDefaultsSet(
        defaults: const BridgeExportDefaults(
          preset: 'YouTube',
          changed: false,
          filenameTemplate: '',
          destination: exportDestinationAsk,
          folder: '',
        ),
      );
      addTearDown(() => exportPresetDelete(name: 'Mine'));
      Future<void> press(String key) async {
        final at = find.byKey(ValueKey<String>(key));
        await tester.ensureVisible(at);
        await tester.tap(at);
        await tester.pumpAndSettle();
      }

      Future<bool?> isDefault() async {
        await press('export-preset-more');
        final label = find.descendant(
            of: find.byKey(const ValueKey('export-preset-set-default')),
            matching: find.byType(MenuLabel));
        return tester.widget<MenuLabel>(label).ticked;
      }

      final comp = await open(tester);
      tester
          .widget<BareDropdown<int>>(
              find.byKey(const ValueKey('export-resolution')))
          .onChanged!(2);
      await tester.pumpAndSettle();
      await press('export-preset-save-as');
      await tester.enterText(
          find.byKey(const ValueKey('export-preset-name')), 'Mine');
      await press('export-preset-save');
      expect(face(tester, 'export-preset'), 'Mine');

      expect(await isDefault(), isFalse);
      await press('export-preset-set-default');
      await settleFrb(tester, until: () => exportDefaultsGet().preset == 'Mine');
      expect(exportDefaultsGet().preset, 'Mine');
      final opening = comp.exportOpening()!;
      expect((opening.spec.preset, opening.spec.width), ('Mine', 960));

      expect(await isDefault(), isTrue);
      await tester.tapAt(const Offset(1, 1));
      await tester.pumpAndSettle();
      await press('export-bitrate-custom');
      expect(await isDefault(), isFalse);
    });

    testWidgets('a preset is fitted again when the composition changes shape',
        (tester) async {
      exportDefaultsSet(
        defaults: const BridgeExportDefaults(
          preset: 'YouTube 4K',
          changed: false,
          filenameTemplate: '',
          destination: exportDestinationAsk,
          folder: '',
        ),
      );
      tester.view.physicalSize = const Size(900, 1400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      Future<void> shape(int width, int height, int fps) async {
        final was = comp.getSettings();
        comp.setSettings(
            settings: BridgeCompSettings(
                name: was.name,
                width: width,
                height: height,
                fpsNum: fps,
                fpsDen: 1,
                duration: was.duration,
                background: was.background,
                shutterAngle: was.shutterAngle,
                motionBlurSamples: was.motionBlurSamples,
                motionBlurLimit: was.motionBlurLimit));
        p.uiState.model.refresh();
        await tester.pump(const Duration(milliseconds: 200));
        await settleFrb(tester);
      }

      num well(String key) => tester
          .widget<DragValueField>(find.descendant(
              of: find.byKey(ValueKey<String>(key)),
              matching: find.byType(DragValueField),
              matchRoot: true))
          .value;
      await shape(1920, 1080, 24);
      p.uiState.setSelectedComp(comp);
      await tester.pumpWidget(hostPanel(
        child: const ExportSettingsPanel(),
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 1400),
      ));
      await settleFrb(tester);
      expect(well('export-resize-width'), 3840);

      await shape(1080, 1920, 120);
      expect((well('export-resize-width'), well('export-resize-height')),
          (2160, 3840));
      expect(well('export-fps'), 60);
      expect(face(tester, 'export-preset'), 'YouTube 4K');
    });

    testWidgets(
        'the panel says how big the file is, how long it takes and what is free',
        (tester) async {
      addTearDown(() => useLocale(const Locale('en')));
      await tester.runAsync(() async {
        for (final (family, stem) in [
          ('Hanken Grotesk', 'HankenGrotesk'),
          ('Paper Mono', 'PaperMono'),
          ('Inter', 'Inter'),
          ('Geist Mono', 'GeistMono'),
        ]) {
          final loader = FontLoader(family);
          for (final weight in ['Regular', 'Medium']) {
            loader.addFont(rootBundle.load('assets/fonts/$stem-$weight.otf'));
          }
          await loader.load();
        }
      });
      final dir = Directory.systemTemp.createTempSync('lumit-export-');
      addTearDown(() => dir.deleteSync(recursive: true));
      exportDefaultsSet(
        defaults: BridgeExportDefaults(
          preset: 'ProRes 422 HQ',
          changed: false,
          filenameTemplate: '',
          destination: 'folder',
          folder: dir.path,
        ),
      );
      final p = freshProject();
      final comp = p.state.project!.newComposition(
          name: 'Small',
          settings: BridgeCompSettings(
              name: 'Small',
              width: 64,
              height: 36,
              fpsNum: 10,
              fpsDen: 1,
              duration: const BridgeRational(num: 1, den: 1),
              background: F32Array4(Float32List.fromList([0, 0, 0, 1])),
              shutterAngle: 180,
              motionBlurSamples: 16,
              motionBlurLimit: 128));
      comp.addSolidLayer();
      var opened = 0;
      Future<void> open(ThemeShape shape) => tester.pumpWidget(hostPanel(
            child: ExportSettingsBody(
              key: ValueKey(opened++),
              comp: comp,
              project: p.state.project,
              colour: p.uiState.colourSummary,
              picker: null,
              region: null,
              cut: false,
              selection: null,
              onClose: () {},
            ),
            state: p.state,
            uiState: p.uiState,
            shape: shape,
            size: const Size(432, 760),
          ));
      final footer = find.byKey(const ValueKey('export-footer'));
      final first = find.byKey(const ValueKey('export-summary'));
      final second = find.byKey(const ValueKey('export-summary-more'));
      final words = find.descendant(of: footer, matching: find.byType(RichText));
      Future<Map<String, double>> heights() async {
        final found = <String, double>{};
        for (final shape in ThemeShape.values) {
          for (final locale in Strings.supportedLocales) {
            useLocale(locale);
            await open(shape);
            final name = '${shape.name} $locale';
            expect(tester.takeException(), isNull, reason: name);
            for (final word in words.evaluate()) {
              final box = word.renderObject! as RenderParagraph;
              expect(box.getMaxIntrinsicWidth(double.infinity),
                  lessThanOrEqualTo(box.size.width + 0.5),
                  reason: '$name ${box.text.toPlainText()}');
            }
            found[name] = tester.getSize(footer).height;
          }
        }
        useLocale(const Locale('en'));
        await open(ThemeShape.studio);
        return found;
      }

      final before = await heights();
      expect(tester.widget<Text>(first).data, '10 frames \u00b7 1.0 s');
      expect(second, findsNothing);
      await tester.pump(const Duration(seconds: 1));
      await settleFrb(tester,
          maxRounds: 1500, until: () => second.evaluate().isNotEmpty);
      expect(tester.widget<Text>(first).data, matches(r'^About \S+ [KM]?B$'));
      expect(tester.widget<Text>(second).data,
          matches(r'^Takes 1 s \u00b7 \S+ [KMGT]?B free$'));
      expect(await heights(), before);
    });

    testWidgets('a queued export keeps the caption files already there',
        (tester) async {
      final dir = Directory.systemTemp.createTempSync('lumit-export-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final srt = File('${dir.path}/words.srt')
        ..writeAsStringSync('1\n00:00:00,500 --> 00:00:02,000\nHello\n');
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Opening titles');
      comp.importCaptions(
          path: srt.path,
          name: 'Captions',
          look: captionLook(CaptionStyle.plain, height: 1080));
      final film = '${dir.path}/film.mp4';
      File('${dir.path}/film.srt').writeAsStringSync('mine');
      final id = comp.queueExport(
          spec: exportPresetGet(name: 'Vertical', comp: comp)!,
          path: film,
          start: false);
      addTearDown(() => exportQueueRemove(id: id));
      tester.view.physicalSize = const Size(1200, 1000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('open-export'),
            onPressed: () => showExportDialogFrb(
                context: context, comp: comp, queued: id),
            child: const Text('Open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1200, 1000),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('open-export')));
      await tester.pumpAndSettle();

      Future<void> pick(String key, String option) async {
        final row = find.byKey(ValueKey<String>(key));
        await tester.ensureVisible(row);
        await tester.tap(row);
        await tester.pumpAndSettle();
        await tester.tap(find.text(option).last);
        await tester.pumpAndSettle();
      }

      await pick('export-captions', l10n.exportCaptionsSrt);
      await pick('export-quality', l10n.exportQualityHalf);
      await tester.tap(find.byKey(const ValueKey('export-save-queued')));
      await tester.pumpAndSettle();
      final row = exportQueueList().singleWhere((item) => item.id == id);
      expect(row.path, endsWith('film_2.mp4'));

      final kept = exportQueueSpec(id: id)!;
      expect((kept.rangeStartFrame, kept.rangeEndFrame), (-1, -1));
      expect(kept.qualityDivisor, 2);
      final sent =
          presetExportSpec(preset: '', stored: kept, start: 0, end: 10);
      expect((sent.width, sent.height), (1080, 1920));
    });

    testWidgets('Overwrite changes nothing until the export starts',
        (tester) async {
      final folder = Directory.systemTemp.createTempSync('lumit-export-');
      addTearDown(() => folder.deleteSync(recursive: true));
      final film = File('${folder.path}/Opening titles.mp4')
        ..writeAsStringSync('finished');
      exportDefaultsSet(
        defaults: BridgeExportDefaults(
          preset: 'Master',
          changed: false,
          filenameTemplate: '{comp}',
          destination: exportDestinationFolder,
          folder: folder.path,
        ),
      );
      Future<void> see(String line) async {
        await settleFrb(tester,
            until: () => find.text(line).evaluate().isNotEmpty);
        expect(find.text(line), findsOneWidget);
      }

      Future<void> press(String key) async {
        await tester.tap(find.byKey(ValueKey<String>(key)));
        await tester.pumpAndSettle();
      }

      await open(tester);
      await see(l10n.exportCheckThere('Opening titles.mp4'));
      expect(face(tester, 'export-path'), 'Opening titles_2.mp4');

      await press('export-check-fix-there');
      await see(l10n.exportCheckOverwrites('Opening titles.mp4'));
      expect(face(tester, 'export-path'), 'Opening titles.mp4');
      await press('export-close');
      expect(film.readAsStringSync(), 'finished');
      expect(folder.listSync(), hasLength(1));

      await press('open-export');
      await press('export-add-to-queue');
      final item = exportQueueList().last;
      addTearDown(() => exportQueueRemove(id: item.id));
      expect(item.path, endsWith('Opening titles_2.mp4'));
      expect(film.readAsStringSync(), 'finished');
    });

    testWidgets('transparency is said where the export has some',
        (tester) async {
      exportDefaultsSet(defaults: nothingSaid);
      const line = ValueKey('export-check-alpha');
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Titles');
      final frames = comp.durationFrames();
      BridgeSpan span(int first, int last) => BridgeSpan(
            inPoint: comp.timeOfFrame(frame: first),
            outPoint: comp.timeOfFrame(frame: last),
            startOffset: comp.timeOfFrame(frame: 0),
          );
      comp.addSolidLayer().setSpan(span: span(0, frames * 5 ~/ 8));
      comp.setWorkArea(span: span(0, frames ~/ 2));
      p.uiState.setSelectedComp(comp);
      const size = Size(500, 1000);
      tester.view
        ..physicalSize = size
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      if (await tester.runAsync(
              () => comp.thumbnail(frame: 0, maxEdge: 64)) ==
          null) {
        return markTestSkipped('no graphics card');
      }
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: size,
        child: const ExportSettingsPanel(),
      ));
      await tester.pump(const Duration(milliseconds: 300));
      await settleFrb(tester, minRounds: 25);
      expect(find.byKey(line), findsNothing);

      final range = find.byKey(const ValueKey('export-span'));
      await tester.ensureVisible(range);
      await tester.tap(range);
      await tester.pumpAndSettle();
      await tester.tap(find.text(l10n.exportSpanWholeComp).last);
      await tester.pump(const Duration(milliseconds: 300));
      await settleFrb(tester,
          until: () => find.byKey(line).evaluate().isNotEmpty);
      expect(find.byKey(line), findsOneWidget);
    });

    testWidgets('a fixed folder and a template fill the destination in',
        (tester) async {
      final folder = Directory.systemTemp
          .createTempSync('lumit-export-defaults')
        ..createSync(recursive: true);
      addTearDown(() => folder.deleteSync(recursive: true));

      exportDefaultsSet(
        defaults: BridgeExportDefaults(
          preset: 'Master',
          changed: false,
          filenameTemplate: '{comp}-delivery',
          destination: exportDestinationFolder,
          folder: folder.path,
        ),
      );

      await open(tester);

      expect(face(tester, 'export-path'), 'Opening titles-delivery.mp4',
          reason: 'the engine substituted {comp} and the dialog put the file '
              'in the folder that was chosen once');
      expect(find.text(l10n.exportNotChosen), findsNothing);
    });
  });

  group('Settings → Export (frb)', () {
    Future<void> open(WidgetTester tester) async {
      tester.view.physicalSize = const Size(1200, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      await tester.pumpWidget(hostPanel(
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('open-settings'),
            onPressed: () => showSettingsWindowFrb(context),
            child: const Text('Open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1200, 900),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('open-settings')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('settings-page-export')));
      await tester.pumpAndSettle();
    }

    testWidgets('a typed template is written to the store', (tester) async {
      exportDefaultsSet(defaults: nothingSaid);

      await open(tester);
      await tester.enterText(
        find.descendant(
          of: find.byKey(const ValueKey('settings-export-template')),
          matching: find.byType(EditableText),
        ),
        '{preset}-{date}',
      );
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();

      expect(exportDefaultsGet().filenameTemplate, '{preset}-{date}');
    });

    testWidgets('a default of somebody\'s own stays until another is chosen',
        (tester) async {
      exportDefaultsSet(defaults: nothingSaid);
      final comp = freshProject().state.project!.newComposition(name: 'Titles');
      await tester.runAsync(() => comp.exportRemember(
            opening: BridgeExportOpening(
              spec: exportPresetGet(name: 'GIF', comp: comp)!,
              base: 'YouTube',
              resolution: 1,
            ),
            asDefault: true,
          ));

      await open(tester);
      expect(face(tester, 'settings-export-preset'), l10n.custom);
      BareDropdown<String> row() => tester.widget<BareDropdown<String>>(
          find.byKey(const ValueKey('settings-export-preset')));
      tester
          .widget<BareDropdown<String>>(
              find.byKey(const ValueKey('settings-export-destination')))
          .onChanged!(exportDestinationProject);
      await tester.pumpAndSettle();
      expect(exportDefaultsGet().changed, isTrue);
      expect(comp.exportOpening()!.spec.codec, 'gif');

      row().onChanged!('');
      await tester.pumpAndSettle();
      expect(face(tester, 'settings-export-preset'),
          l10n.settingsExportPresetLast);
      row().onChanged!('YouTube 4K');
      await tester.pumpAndSettle();
      expect(comp.exportOpening()!.spec.preset, 'YouTube 4K');
    });
  });
}
