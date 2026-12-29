import 'dart:io' show Directory;

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/export_timeline_frb.dart';
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/shell/export_queue_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/strip.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:uuid/uuid.dart';

import 'export_harness.dart';
import 'frb_test_support.dart';

const _start = ValueKey('export-timeline-start');
const _end = ValueKey('export-timeline-end');
const _state = ValueKey('export-timeline-state');
const _back = ValueKey('export-timeline-back');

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
          child: ExportTimelinePanel(read: (_, frame, __) async {
            asked.add(frame);
            return null;
          }),
        ),
      ]),
    ));
    await settleFrb(tester);
  }

  int queue(String name,
      {required int from, required int to, CompositionReference? of}) {
    final id = (of ?? comp).queueExport(
        spec: exportSpecOver(spec: plainSpec(end: to), first: from, end: to),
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
        queued: null,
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

      await tester.tap(find.byKey(_start), kind: PointerDeviceKind.mouse);
      await shown(tester);
      await press(tester, LogicalKeyboardKey.arrowRight);
      expect((row(first).rangeStartFrame, row(first).rangeEndFrame), (11, 60));
      expect((row(second).rangeStartFrame, row(second).rangeEndFrame),
          (0, frames));
      expect(settings(), (0, frames));

      await tester.tapAt(tester.getTopLeft(find.byType(ExportSettingsPanel)) +
          const Offset(4, 4));
      await shown(tester);
      expect(ui.exportSession.looked, isNull);
      expect(find.byKey(_state), findsNothing);
      expect(ui.exportSession.shown?.range, (0, frames));
    });

    check('the export being made is followed until something else is picked', (tester) async {
      final session = ui.exportSession;
      final other = state.project!.newComposition(name: 'Teaser');
      state.notifyDocumentChanged();
      final first = queue('first', from: 0, to: 40);
      final second = queue('second', from: 0, to: 40, of: other);
      session.refresh();
      BridgeExportQueueItem at(int id, BridgeExportQueueState state) {
        final item = row(id);
        return BridgeExportQueueItem(
            byScript: item.byScript,
            id: item.id,
            groupName: item.groupName,
            comp: item.comp,
            compName: item.compName,
            path: item.path,
            preset: item.preset,
            codec: item.codec,
            rangeStartFrame: item.rangeStartFrame,
            rangeEndFrame: item.rangeEndFrame,
            height: item.height,
            fps: item.fps,
            state: state,
            job: item.job,
            also: item.also,
            facts: item.facts);
      }

      const running = BridgeExportQueueState.running(
          frame: 10, total: 40, encoder: '', paused: false);
      void now(int id) {
        final items = [
          for (final each in [first, second])
            at(each, each == id ? running : const BridgeExportQueueState.waiting()),
        ];
        session.rows.value = items;
        session.observeQueue(items);
      }

      now(first);
      await shown(tester);
      expect((session.following, session.looked?.id), (true, first));
      expect(find.byKey(_start), findsNothing);
      expect(find.byKey(_end), findsNothing);
      expect(find.textContaining('%'), findsWidgets);

      now(second);
      await shown(tester);
      expect((session.following, session.looked?.id), (true, second));
      expect(ui.selectedComp, other);

      ui.scrubTo(5);
      expect(session.following, isFalse);
      now(first);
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
