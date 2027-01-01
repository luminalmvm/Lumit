import 'dart:io' show Directory;

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/export_timeline_frb.dart';
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/shell/export_queue_frb.dart';
import 'package:lumit_flutter/shell/export_queue_rows.dart'
    show exportFailedNotice;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/files.dart';
import 'package:lumit_flutter/src/rust/api/export/session.dart';
import 'package:lumit_flutter/src/rust/api/export/strip.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/middle_ellipsis.dart';
import 'package:uuid/uuid.dart';

import 'export_harness.dart';
import 'frb_test_support.dart';

const _start = ValueKey('export-timeline-start');
const _end = ValueKey('export-timeline-end');
const _state = ValueKey('export-timeline-state');
const _back = ValueKey('export-timeline-back');
const _noise = ValueKey('export-make-a-noise');
const _save = ValueKey('export-save-queued');
const _cancel = ValueKey('export-cancel-queued');

void main() {
  setUpAll(initEngineForTests);

  late LumitState state;
  late LumitUiState ui;
  late CompositionReference comp;
  late int frames;
  final asked = <int>[];

  Future<void> open(WidgetTester tester) async {
    final p = freshProject();
    state = p.state;
    ui = p.uiState;
    comp = state.project!.newComposition(name: 'Titles');
    comp.addSolidLayer();
    comp.setMarkers(markers: [
      BridgeMarker(
          id: UuidValue.fromString(const Uuid().v4()),
          time: comp.timeOfFrame(frame: 24),
          label: 'Chorus',
          durationFrames: 48,
          isBeat: false),
    ]);
    frames = comp.durationFrames();
    asked.clear();
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    ui.setSelectedComp(comp);
    ui.rememberSession();
    ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
    const size = Size(1200, 760);
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      state: state,
      uiState: ui,
      size: size,
      child: Column(children: [
        const Expanded(
          child: Row(children: [
            Expanded(child: ExportSettingsPanel()),
            Expanded(child: ExportQueuePanel()),
          ]),
        ),
        SizedBox(
          height: 220,
          child: ExportTimelinePanel(read: (_, frame, __, ___) async {
            asked.add(frame);
            return null;
          }),
        ),
      ]),
    ));
    await settleFrb(tester);
  }

  int queue(String name,
      {required int from,
      required int to,
      CompositionReference? of,
      List<BridgeExportAlso> also = const []}) {
    final spec = exportSpecOver(spec: plainSpec(end: to), first: from, end: to);
    final id = (of ?? comp).queueExport(
        spec: exportSpecJob(
            spec: spec, also: also, makeANoise: false, openFolder: false),
        path: '${Directory.systemTemp.path}/$name.mp4',
        start: false);
    addTearDown(() {
      exportQueueCancel(id: id);
      exportQueueRemove(id: id);
    });
    return id;
  }

  Future<void> shown(WidgetTester tester) async {
    await tester.pump();
    await tester.pump();
  }

  Future<void> press(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyEvent(key);
    await shown(tester);
  }

  (int, int)? settings() => ui.exportSource.value?.range;

  BridgeExportQueueItem row(int id) =>
      exportQueueList().singleWhere((item) => item.id == id);

  bool noise(WidgetTester tester) =>
      tester.widget<HouseCheckbox>(find.byKey(_noise)).value;

  bool kept(int id) => exportQueueSpec(id: id)!.makeANoise;

  Future<void> tap(WidgetTester tester, Finder at) async {
    await tester.tap(at);
    await shown(tester);
  }

  BridgeExportQueueItem at(int id, BridgeExportQueueState state,
      {BridgeExportStopped? stopped,
      BridgeExportFault? fault,
      BridgeExportPart? part,
      String? path}) {
    final item = row(id);
    return BridgeExportQueueItem(
        byScript: item.byScript,
        id: item.id,
        groupName: item.groupName,
        comp: item.comp,
        compName: item.compName,
        path: path ?? item.path,
        preset: item.preset,
        codec: item.codec,
        rangeStartFrame: item.rangeStartFrame,
        rangeEndFrame: item.rangeEndFrame,
        height: item.height,
        fps: item.fps,
        state: state,
        stopped: stopped,
        fault: fault,
        partly: part,
        job: item.job,
        also: item.also,
        facts: item.facts);
  }

  const running = BridgeExportQueueState.running(
      frame: 10, total: 40, encoder: '', paused: false);

  void now(int id, List<int> all) {
    final items = [
      for (final each in all)
        at(each, each == id ? running : const BridgeExportQueueState.waiting()),
    ];
    ui.exportSession.rows.value = items;
    ui.exportSession.observeQueue(items);
  }

  void check(String name, Future<void> Function(WidgetTester tester) body) =>
      testWidgets(name, (tester) async {
        await open(tester);
        await body(tester);
        ui.exportSession.observeQueue(const []);
        ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
        await tester.pumpWidget(const SizedBox());
        await settleFrb(tester);
      });

  group('Export timeline', () {
    check('the handles set the range by mouse and by keyboard', (tester) async {
      expect(settings(), (0, frames));
      expect(asked, isNotEmpty);
      expect(asked.toSet(), hasLength(asked.length));

      await tester.drag(find.byKey(_start), const Offset(300, 0),
          kind: PointerDeviceKind.mouse);
      await shown(tester);
      final (from, to) = settings()!;
      expect(from, inInclusiveRange(frames ~/ 5, frames ~/ 3));
      expect(to, frames);
      expect(ui.playheadFrame.value, from);

      await press(tester, LogicalKeyboardKey.arrowRight);
      expect(settings(), (from + 1, frames));
      await press(tester, LogicalKeyboardKey.home);
      expect(settings(), (0, frames));

      await tester.tap(find.byKey(_end), kind: PointerDeviceKind.mouse);
      await shown(tester);
      await press(tester, LogicalKeyboardKey.arrowLeft);
      expect(settings(), (0, frames - 1));
      expect(ui.playheadFrame.value, frames - 2);
      await tester.drag(find.byKey(_end), const Offset(-3000, 0),
          kind: PointerDeviceKind.mouse);
      await shown(tester);
      expect(settings(), (0, 1));
    });

    check('a region is exported alone until it is pressed again', (tester) async {
      await tester.tap(find.text('Chorus'));
      await shown(tester);
      expect(settings(), (24, 72));
      expect(ui.playheadFrame.value, 24);
      await tester.tap(find.text('Chorus'));
      await shown(tester);
      expect(settings(), (0, frames));

      ui.exportSession.target.value = (
        comp: comp,
        on: null,
        cut: false,
        timeRange: (start: 0, end: 10),
      );
      await tester.pump();
      await tester.tap(find.text('Chorus'));
      await shown(tester);
      expect(settings(), (24, 72));
    });

    check('a waiting row is trimmed on its own', (tester) async {
      final first = queue('first', from: 10, to: 60);
      final second = queue('second', from: 0, to: frames);
      ui.exportSession.refresh();
      await shown(tester);
      expect(find.byKey(_state), findsNothing);

      await tester.tap(find.text('first.mp4'));
      await shown(tester);
      expect(ui.exportSession.looked?.id, first);
      expect(find.byKey(_state), findsOneWidget);
      expect(ui.exportSession.shown?.range, (10, 60));
      expect(ui.playheadFrame.value, 10);
      expect(settings(), (10, 60));

      await tester.tap(find.byKey(_start), kind: PointerDeviceKind.mouse);
      await shown(tester);
      await press(tester, LogicalKeyboardKey.arrowRight);
      expect((row(first).rangeStartFrame, row(first).rangeEndFrame), (11, 60));
      expect((row(second).rangeStartFrame, row(second).rangeEndFrame),
          (0, frames));
      expect(settings(), (11, 60));

      await tester.tapAt(tester.getTopLeft(find.byType(ExportSettingsPanel)) +
          const Offset(4, 4));
      await shown(tester);
      expect(ui.exportSession.looked?.id, first);
      await tester.tapAt(tester.getCenter(find.byType(ExportQueuePanel)));
      await shown(tester);
      expect(ui.exportSession.looked, isNull);
      expect(settings(), (0, frames));
      expect(find.byKey(_state), findsNothing);
      expect(ui.exportSession.shown?.range, (0, frames));
    });

    check('a waiting row keeps what is changed in its settings', (tester) async {
      final other = state.project!.newComposition(name: 'Teaser');
      state.notifyDocumentChanged();
      await settleFrb(tester);
      final first = queue('first', from: 10, to: 60);
      final second = queue('second', from: 0, to: 40);
      final small = BridgeExportAlso(
          codec: 'h264',
          suffix: '_small',
          spec: exportSpecElsewhere(
              spec: plainSpec(end: 40), width: 640, height: 360));
      final third =
          queue('third', from: 0, to: 40, of: other, also: [small]);
      ui.exportSession.refresh();
      await shown(tester);
      expect(find.byKey(_save), findsNothing);
      await tap(tester, find.byKey(_noise));
      await tester.drag(find.byKey(_end), const Offset(-300, 0),
          kind: PointerDeviceKind.mouse);
      await shown(tester);
      final own = settings();

      await tap(tester, find.text('first.mp4'));
      expect(noise(tester), isFalse);
      await tap(tester, find.byKey(_noise));
      expect(kept(first), isFalse);
      ui.exportSession.trim(row(first), 20, 50);
      await shown(tester);
      expect((row(first).rangeStartFrame, row(first).rangeEndFrame), (20, 50));
      expect((kept(first), noise(tester), settings()), (false, true, (20, 50)));

      await tap(tester, find.text('second.mp4'));
      expect((kept(first), noise(tester)), (true, false));
      expect((row(first).rangeStartFrame, row(first).rangeEndFrame), (20, 50));
      await tap(tester, find.byKey(_noise));
      await tap(tester, find.byKey(_cancel));
      expect(kept(second), isFalse);
      expect(ui.exportSession.looked, isNull);
      expect((noise(tester), settings()), (true, own));

      await tap(tester, find.byKey(ValueKey('export-queue-item-$third')));
      expect(ui.selectedComp, other);
      expect(noise(tester), isFalse);
      await tap(tester, find.byKey(_noise));
      await tap(tester, find.byKey(_save));
      expect(kept(third), isTrue);
      expect(exportQueueSpec(id: third)!.also.single.spec?.width, 640);
      expect(noise(tester), isFalse);
      ui.setSelectedComp(comp);
      await shown(tester);
      expect((noise(tester), settings()), (true, own));
    });

    check('a look at a row leaves its settings as they were', (tester) async {
      String said(int id) {
        final s = exportQueueSpec(id: id)!;
        return [
          s.preset, s.codec, s.width, s.height, s.bitrateMbps, s.peakMbps,
          s.maxBytes, s.bitrateAuto, s.constantBitrate, s.fps,
          s.rangeStartFrame, s.rangeEndFrame, s.includeAudio, s.audioBitRate,
          s.audioRate, s.audioDepth, s.audioChannels, s.depth, s.alphaChannel,
          s.straightAlpha, s.colourSpace, s.resample, s.cropTop, s.cropLeft,
          s.cropBottom, s.cropRight, s.fill, s.useRegionOfInterest,
          for (final m in s.metadata) '${m.key}=${m.value}',
          s.qualityDivisor, s.effects, s.honourSolo, s.renderGuides,
          s.motionBlur, s.retimeBlend, s.useProxies, s.makeANoise,
          s.openFolder, s.gifDither, s.gifPalettePerFrame, s.gifPlays,
          s.captions, s.loudness?.lufs, s.stems, s.also.length,
        ].join('|');
      }

      final first = queue('first', from: 0, to: 40);
      queue('second', from: 0, to: 40);
      ui.exportSession.refresh();
      await shown(tester);
      final before = (said(first), row(first).path);
      await tap(tester, find.text('first.mp4'));
      await tap(tester, find.byKey(_noise));
      await tap(tester, find.byKey(_noise));
      await tap(tester, find.text('second.mp4'));
      expect((said(first), row(first).path), before);
    });

    check('a change that cannot be saved stays with its row', (tester) async {
      final first = queue('first', from: 0, to: 40);
      queue('second', from: 0, to: 40);
      ui.exportSession.refresh();
      await shown(tester);
      await tap(tester, find.text('first.mp4'));
      await tap(tester, find.byKey(const ValueKey('export-also-add')));
      await tester.enterText(
          find.byKey(const ValueKey('export-also-suffix-0')), 'a/b');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await shown(tester);

      await tap(tester, find.text('second.mp4'));
      expect(ui.exportSession.looked?.id, first);
      final why = find.textContaining('cannot be part of a file name');
      expect(why, findsOneWidget);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
      await shown(tester);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
      ui.exportSession.refresh();
      await shown(tester);
      expect(ui.exportSession.looked?.id, first);
      expect(why, findsOneWidget);
    });

    check('a row that starts closes its settings', (tester) async {
      final first = queue('first', from: 0, to: 40);
      final second = queue('second', from: 0, to: 40);
      ui.exportSession.refresh();
      await shown(tester);
      final said = l10n.exportStartedUnchanged('second.mp4');
      for (final changed in [false, true]) {
        await tap(
            tester,
            find.descendant(
                of: find.byType(ExportQueuePanel),
                matching: find.text('second.mp4')));
        if (changed) await tap(tester, find.byKey(_noise));
        now(second, [first, second]);
        await shown(tester);
        expect(find.byKey(_save), findsNothing);
        expect(noise(tester), isFalse);
        expect(state.notice.value?.message, changed ? said : isNot(said));
        expect(kept(second), isFalse);
        ui.exportSession.observeQueue(const []);
        ui.exportSession.refresh();
        await shown(tester);
      }
    });

    check('the bar of a running row leaves its name the whole line',
        (tester) async {
      final first = queue('first', from: 0, to: 40);
      now(first, [first]);
      await shown(tester);
      Rect at(Finder of) => tester.getRect(find.descendant(
          of: find.byKey(ValueKey('export-queue-item-$first')), matching: of));
      final bar = at(find.byType(HouseProgressBar));
      final name = at(find.byType(MiddleEllipsis));
      final percent = at(find.text(l10n.exportQueuePercent(25)));
      expect((bar.left, bar.right), (name.left, percent.right));
      expect(bar.top, greaterThanOrEqualTo(name.bottom));
      expect(percent.left - name.right, 8);
      expect(at(find.byKey(ValueKey('export-queue-line-$first'))).top,
          greaterThanOrEqualTo(bar.bottom));
    });

    check('a stopped row says why and what it kept, and shows its layer',
        (tester) async {
      final first = queue('first', from: 0, to: 40);
      final layer = comp.getLayers().single;
      Finder button(String name) =>
          find.byKey(ValueKey('export-queue-$name-$first'));
      Future<void> stop(BridgeExportStopped stopped) async {
        ui.exportSession.rows.value = [
          at(first, const BridgeExportQueueState.failed(error: 'Blur stopped'),
              path: 'first.mp4',
              stopped: stopped,
              fault: BridgeExportFault(layer: layer.internallayerId, frame: 30)),
        ];
        await shown(tester);
      }

      await stop(const BridgeExportStopped(
          frames: 12, total: 40, full: true, needs: 0, free: 0));
      expect(find.text(l10n.exportFramesKept('12', '40')), findsOneWidget);
      expect(find.text(l10n.exportNoSpace), findsWidgets);
      expect(button('carry'), findsOneWidget);
      expect(button('move'), findsOneWidget);
      expect(button('layer'), findsNothing);

      await stop(const BridgeExportStopped(
          frames: 12, total: 40, full: false, needs: 0, free: 0));
      expect(find.text('Blur stopped'), findsWidgets);
      expect(button('move'), findsNothing);
      await tap(tester, button('layer'));
      expect(ui.workspace.activePreset, isNot(WorkspacePreset.export));
      expect(ui.playheadFrame.value, 30);
      expect(ui.selectedLayers.value.map((l) => l.internallayerId),
          [layer.internallayerId]);
    });

    check('a row that finished some of its files says so and shows them',
        (tester) async {
      final first = queue('first', from: 0, to: 40);
      Finder folder() => find.byKey(ValueKey('export-queue-part-$first'));
      Future<void> fail(BridgeExportPart? part) async {
        ui.exportSession.rows.value = [
          at(first, const BridgeExportQueueState.failed(error: 'c.mp4: full'),
              path: 'first.mp4', part: part),
        ];
        await shown(tester);
      }

      await fail(null);
      await tap(tester, find.text('first.mp4'));
      expect(find.text(l10n.exportQueueFailed), findsOneWidget);
      expect(folder(), findsNothing);

      await fail(const BridgeExportPart(
          finished: ['a.mov', 'b.webm'], failed: ['c.mp4']));
      expect(
          find.text('${l10n.exportQueueRunDone(2, 3)} · '
              '${l10n.exportQueueRunFailed(1)}'),
          findsOneWidget);
      expect(folder(), findsOneWidget);
    });

    check('a failed export is announced by what failed', (tester) async {
      final first = queue('first', from: 0, to: 40);
      String said(List<String>? failed) => exportFailedNotice(
          at(first, const BridgeExportQueueState.failed(error: 'full'),
              path: 'out/first.mp4',
              part: failed == null
                  ? null
                  : BridgeExportPart(finished: ['out/a.mov'], failed: failed)),
          'full');
      expect(said(null), l10n.exportFailed('first.mp4'));
      expect(said(['out/b.png']), l10n.exportFailed('b.png'));
      expect(said(['out/b.png', 'out/c.webm']),
          l10n.exportFailed(l10n.templateRowsFiles(2)));
      expect(exportFailedNotice(null, 'full'), l10n.exportFailed('full'));
    });

    check('the arrows pick rows and stay in the queue', (tester) async {
      final first = queue('first', from: 0, to: 40);
      final second = queue('second', from: 0, to: 40);
      ui.exportSession.refresh();
      await shown(tester);
      bool inQueue() =>
          FocusManager.instance.primaryFocus!.context!
              .findAncestorWidgetOfExactType<ExportQueuePanel>() !=
          null;
      Focus.of(tester.element(find.text('first.mp4'))).requestFocus();
      await shown(tester);
      await press(tester, LogicalKeyboardKey.enter);
      expect((ui.exportSession.looked?.id, inQueue()), (first, true));
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect((ui.exportSession.looked?.id, inQueue()), (second, true));
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect((ui.exportSession.looked?.id, inQueue()), (second, true));
      await press(tester, LogicalKeyboardKey.arrowUp);
      expect((ui.exportSession.looked?.id, inQueue()), (first, true));
      await press(tester, LogicalKeyboardKey.escape);
      expect((ui.exportSession.looked, inQueue()), (null, true));
      expect(find.byKey(_save), findsNothing);
    });

    check('the export being made is followed until something else is picked', (tester) async {
      final session = ui.exportSession;
      final other = state.project!.newComposition(name: 'Teaser');
      state.notifyDocumentChanged();
      await settleFrb(tester);
      final first = queue('first', from: 0, to: 40);
      final second = queue('second', from: 0, to: 40, of: other);
      session.refresh();
      now(first, [first, second]);
      await shown(tester);
      expect((session.following, session.looked?.id), (true, first));
      expect(find.byKey(_start), findsNothing);
      expect(find.byKey(_end), findsNothing);
      expect(find.textContaining('%'), findsWidgets);

      now(second, [first, second]);
      await shown(tester);
      expect((session.following, session.looked?.id), (true, second));
      expect(ui.selectedComp, other);

      ui.scrubTo(5);
      expect(session.following, isFalse);
      now(first, [first, second]);
      await shown(tester);
      expect((session.following, session.looked?.id), (false, second));

      session.pick(session.rows.value.first);
      await shown(tester);
      expect((session.following, session.looked?.id), (true, first));
      session.pick(session.rows.value.last);
      await shown(tester);
      expect((session.following, session.looked?.id), (false, second));
      expect(find.byKey(_start), findsOneWidget);
    });

    check('Edit in goes back at the same frame, and Export returns', (tester) async {
      final id = queue('first', from: 10, to: 60);
      ui.exportSession.refresh();
      await shown(tester);
      await tester.tap(find.text('first.mp4'));
      await shown(tester);
      expect(find.text('Edit in Compositing'), findsOneWidget);
      ui.scrubTo(30);
      await tester.tap(find.byKey(_back));
      await shown(tester);
      expect(ui.workspace.activePreset, WorkspacePreset.edit);
      expect(ui.playheadFrame.value, 30);

      ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
      await shown(tester);
      expect(ui.exportSession.looked?.id, id);
      expect(ui.playheadFrame.value, 30);

      ui.workspace.applyWorkspacePreset(WorkspacePreset.colour);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
      await shown(tester);
      expect(find.text('Edit in Colour'), findsOneWidget);
    });
  }, skip: !engineAvailable);
}
