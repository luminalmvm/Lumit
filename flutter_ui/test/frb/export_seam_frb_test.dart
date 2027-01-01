// The export seam's new surface.
//
// What only Dart can prove is asserted here; the behaviour behind each field is
// covered by the engine's own tests. One thing would compile away silently if it
// were only tested in Rust:
//
// * **The generated defaults.** Every field these decisions added is optional in
//   the Dart constructor, so a caller that sets none of them — the export dialog
//   as it stands today — still compiles and still asks for the export Lumit has
//   always written. A required field would break that call site, which is how a
//   seam quietly forces a frontend change it has no business forcing.

import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/activity.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/export_session.dart';

import 'export_harness.dart';
import 'frb_test_support.dart';
import 'test_signal.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);
  setUpAll(initTestSignals);
  tearDownAll(removeTestSignals);

  test('Export comparison delivers the requested pictures in order', () async {
    final session = freshProject();
    final comp = session.state.project!.newComposition(name: 'Compare');
    comp.addSolidLayer();
    for (final (rate, playback, expected) in [
      (0.0, false, [(43, 1)]),
      (0.0, true, [(41, 1), (42, 1), (43, 1)]),
      (comp.fps() / 2, true, [(41, 2), (43, 1)]),
      (comp.fps() * 2, true, [(41, 1), (42, 1), (43, 1)]),
    ]) {
      final spec = plainSpec(start: 41, end: 44, fps: rate);
      final shown = <(int, int)>[];
      await for (final sample in comp.encodedPreview(spec: spec, playback: playback)) {
        shown.add((spec.rangeStartFrame + sample.offset, sample.duration));
        expect(sample.rgba.length, sample.width * sample.height * 4);
        expect(sample.rgba[3], 255);
      }
      expect(shown, expected);
    }
  });

  test('refreshing a queued edit cannot substitute a different composition', () {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Deliver');
    final other = project.newComposition(name: 'Other');
    comp.addSolidLayer();
    final id = comp.queueExport(spec: plainSpec(end: 5), path: 'example.mp4', start: false);
    addTearDown(() => exportQueueRemove(id: id));
    exportQueuePause(id: id, paused: true);
    expect(other.updateExportSnapshot(id: id), isFalse);
    comp.addSolidLayer();
    expect(comp.updateExportSnapshot(id: id), isTrue);
    final job = exportQueueList().singleWhere((item) => item.id == id);
    expect(job.comp, comp.internalid);
    expect(job.held, isTrue);
    expect(job.rangeEndFrame, 5);
    expect(job.state, isA<BridgeExportQueueState_Waiting>());
  });

  test('resuming a paused picture takes new sound from the start', () async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Deliver');
    comp.addSolidLayer();
    final dir = await Directory.systemTemp.createTemp('lumit-revise-');
    final path = '${dir.path}/revised.mp4';
    final id = comp.queueExport(spec: plainSpec(end: 120), path: path, start: false);
    addTearDown(() async {
      exportQueueRemove(id: id);
      await dir.delete(recursive: true);
    });
    exportQueueStart();
    var changed = false;
    for (var i = 0; i < 12000; i++) {
      final item = exportQueueList().singleWhere((row) => row.id == id);
      final state = item.state;
      if (state is BridgeExportQueueState_Failed) fail(state.toString());
      if (state is BridgeExportQueueState_Done) {
        expect(changed, isTrue);
        final media = await project.importFootage(path: path).mediaInfo();
        expect(media?.audioCodec, 'aac');
        return;
      }
      if (!changed && state is BridgeExportQueueState_Running && state.frame >= 40) {
        exportQueuePause(id: id, paused: true);
        expect(item.activity?.canRevise, isTrue);
        expect(comp.exportHasEdits(id: id), isFalse);
        comp.addFootageLayer(footage: project.importFootage(path: toneWavFile()));
        expect(comp.exportHasEdits(id: id), isTrue);
        expect(comp.updateExportSnapshot(id: id), isTrue);
        changed = true;
      }
      await Future<void>.delayed(const Duration(milliseconds: 5));
    }
    exportQueueCancel(id: id);
    fail('The revised export did not finish');
  });

  testWidgets('Export again repeats the last export and keeps its file',
      (tester) async {
    final session = freshProject();
    final comp = session.state.project!.newComposition(name: 'Deliver');
    comp.addSolidLayer();
    final dir = Directory.systemTemp.createTempSync('lumit-again-');
    final file = File('${dir.path}/deliver.mp4');
    addTearDown(() {
      for (final item in exportQueueList()) {
        exportQueueRemove(id: item.id);
      }
      dir.deleteSync(recursive: true);
    });
    session.uiState.setSelectedComp(comp);
    await tester.pumpWidget(hostPanel(
        child: const SizedBox(), state: session.state, uiState: session.uiState));
    final context = tester.element(find.byType(SizedBox).last);
    Future<List<String>> again() async {
      exportAgain(context, comp);
      final done = await tester.runAsync(() async {
        for (var i = 0; i < 6000; i++) {
          final rows = exportQueueList();
          if (rows.every((r) => r.state is BridgeExportQueueState_Done)) {
            return [for (final r in rows) File(r.path).uri.pathSegments.last];
          }
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        return exportQueueList().map((r) => '${r.state}').toList();
      });
      await tester.pump();
      return done!;
    }

    expect(await again(), isEmpty);
    expect(session.uiState.exportSession.target.value?.comp, comp);

    comp.queueExport(spec: plainSpec(end: 3), path: file.path, start: true);
    await tester.runAsync(() async {
      while (exportQueueList().single.state is! BridgeExportQueueState_Done) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
      }
    });
    file.writeAsStringSync('kept');
    expect(await again(), ['deliver.mp4', 'deliver_2.mp4']);
    expect(file.readAsStringSync(), 'kept');

    session.uiState.exportSession.over.add(comp);
    final second = File('${dir.path}/deliver_2.mp4')..writeAsStringSync('old');
    expect(await again(), hasLength(3));
    expect(second.readAsBytesSync().length, greaterThan(100));
    expect(dir.listSync(), hasLength(2));
    session.uiState.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    await tester.pumpWidget(const SizedBox());
    await settleFrb(tester);
  });

  test('cancelling after a revision preserves the prior delivery', () async {
    final session = freshProject();
    final comp = session.state.project!.newComposition(name: 'Deliver');
    comp.addSolidLayer();
    final dir = await Directory.systemTemp.createTemp('lumit-revise-stop-');
    final file = File('${dir.path}/deliver.mp4');
    await file.writeAsString('previous delivery');
    final id = comp.queueExport(spec: plainSpec(end: 120), path: file.path, start: false);
    addTearDown(() async {
      exportQueueRemove(id: id);
      await dir.delete(recursive: true);
    });
    exportQueueStart();
    var changed = false;
    for (var i = 0; i < 1200; i++) {
      final item = exportQueueList().singleWhere((row) => row.id == id);
      final state = item.state;
      if (state is BridgeExportQueueState_Failed) {
        expect(changed, isTrue);
        expect(await file.readAsString(), 'previous delivery');
        expect(await dir.list().length, 1);
        return;
      }
      if (!changed && state is BridgeExportQueueState_Running && state.frame >= 35) {
        exportQueuePause(id: id, paused: true);
        comp.addSolidLayer();
        expect(comp.restartExport(id: id), isTrue);
        changed = true;
        exportQueueCancel(id: id);
      }
      await Future<void>.delayed(const Duration(milliseconds: 5));
    }
    exportQueueCancel(id: id);
    fail('The revised export did not stop');
  });

  test('a queue start never authorises later additions to write files', () async {
    final session = freshProject();
    final comp = session.state.project!.newComposition(name: 'Deliver');
    comp.addSolidLayer();
    final dir = await Directory.systemTemp.createTemp('lumit-queue-');
    final spec = plainSpec(end: 5);
    int add(String name) => comp.queueExport(
        spec: spec, path: '${dir.path}/$name.mp4', start: false);
    final first = add('first');
    exportQueueStart();
    final next = add('next');
    final copy = exportQueueAgain(id: next)!;
    exportQueueUpdate(id: copy, spec: spec, path: '${dir.path}/copy.mp4');
    final ids = [first, next, copy];
    addTearDown(() async {
      for (final id in ids) {
        exportQueueRemove(id: id);
      }
      await dir.delete(recursive: true);
    });
    for (var i = 0; i < 400; i++) {
      final item = exportQueueList().singleWhere((row) => row.id == first);
      if (item.state is BridgeExportQueueState_Done) break;
      if (item.state is BridgeExportQueueState_Failed) fail(item.state.toString());
      await Future<void>.delayed(const Duration(milliseconds: 25));
    }
    expect(exportQueueGoesOn(), isFalse);
    ids.add(add('after'));
    final jobs = exportQueueList();
    expect(jobs.singleWhere((i) => i.id == first).state,
        isA<BridgeExportQueueState_Done>());
    for (final id in ids.skip(1)) {
      final job = jobs.singleWhere((i) => i.id == id);
      expect(job.state, isA<BridgeExportQueueState_Waiting>());
      expect(await File(job.path).exists(), isFalse);
    }
  });

  test('exporting template rows leaves unrelated output files alone', () async {
    final session = freshProject();
    final comp = session.state.project!.newComposition(name: 'Deliver');
    comp.addSolidLayer();
    comp.addMenuControl(label: 'Choice', options: ['A', 'B'], layerName: 'Picker');
    final dir = await Directory.systemTemp.createTemp('lumit-batch-');
    final data = await File('${dir.path}/batch.csv').writeAsString('Choice\nA\nB\n');
    await comp.linkData(path: data.path, folder: 'Data');
    final spec = plainSpec(end: 3);
    bool inBatch(BridgeExportQueueItem item) => item.path.startsWith(dir.path);
    final held = comp.queueExport(spec: spec, path: '${dir.path}/held.mp4', start: false);
    addTearDown(() async {
      for (final item in exportQueueList().where(inBatch)) {
        exportQueueRemove(id: item.id);
      }
      await dir.delete(recursive: true);
    });
    expect(comp.queueDataRows(spec: spec, rows: [0, 1], pattern: 'row-{row}',
        folder: dir.path, skipFaulty: false, start: true), 2);
    for (var i = 0; i < 400 && exportQueueGoesOn(); i++) {
      exportQueueList();
      await Future<void>.delayed(const Duration(milliseconds: 25));
    }
    final jobs = exportQueueList().where(inBatch);
    final waiting = jobs.singleWhere((item) => item.id == held);
    expect(waiting.state, isA<BridgeExportQueueState_Waiting>());
    expect(await File(waiting.path).exists(), isFalse);
    final done = jobs.where((item) => item.state is BridgeExportQueueState_Done);
    expect(done, hasLength(2));
    for (final item in done) {
      expect(await File(item.path).length(), greaterThan(0));
    }
  });

  test('exporting the entire edit keeps audio beyond a fixed boundary', () async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newTimeline(name: 'Whole edit');
    comp.setAutomaticDuration(automatic: false);
    final input = toneWavFile();
    comp.addFootageLayer(footage: project.importFootage(path: input));
    final end = comp.durationInfo().$2;
    expect(end, 30);
    expect(comp.durationFrames(), 1);
    final file = File('$input.out.wav');
    comp.startExport(path: file.path, spec: plainSpec(
        codec: 'wav', audioRate: 48000, audioDepth: 16, end: end));
    for (var i = 0; i < 400; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 25));
      final state = exportPoll();
      if (state is BridgeExportState_Failed) fail(state.error);
      if (state is BridgeExportState_Done) {
        final bytes = await file.readAsBytes();
        final header = ByteData.sublistView(bytes);
        var offset = 12;
        while (String.fromCharCodes(bytes, offset, offset + 4) != 'data') {
          final size = header.getUint32(offset + 4, Endian.little);
          offset += 8 + size + (size.isOdd ? 1 : 0);
        }
        final stride = header.getUint16(32, Endian.little);
        expect(header.getUint32(offset + 4, Endian.little), 24000 * stride);
        expect(bytes.skip(bytes.length - 4000).any((b) => b > 1), isTrue);
        expect(comp.durationFrames(), 1);
        return;
      }
    }
    exportCancel();
    fail('The audio export did not finish');
  });

  group('Export seam (frb)', () {
    testWidgets('a queue goes on with its window closed', (tester) async {
      final folder = Directory.systemTemp.createTempSync('lumit-queue');
      addTearDown(() => folder.deleteSync(recursive: true));
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      final ids = [
        for (var i = 0; i < 3; i++)
          comp.queueExport(
              spec: plainSpec(codec: 'png', end: 2),
              path: '${folder.path}/$i.png',
              start: true),
      ];
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: const ActivityHost(child: SizedBox()),
      ));
      int frames() => folder
          .listSync(recursive: true)
          .where((f) => f.path.endsWith('.png'))
          .length;
      for (var i = 0; i < 60; i++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 200)));
        await tester.pump(const Duration(milliseconds: 600));
        if (frames() == 6) break;
      }
      expect(frames(), 6);
      for (final id in ids) {
        exportQueueRemove(id: id);
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 5));
    }, skip: !engineAvailable);
  });
}
