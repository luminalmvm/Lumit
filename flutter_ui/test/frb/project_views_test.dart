// The Project panel's ways of looking: Project and Library, the folders beside
// the items, a folder opened by itself, pictures and filmstrips.

import 'dart:async';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui show Image;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show BaseHandler, NormalTask;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/asset_preview_frame.dart';
import 'package:lumit_flutter/panels/preset_library.dart';
import 'package:lumit_flutter/panels/preset_preview_engine.dart';
import 'package:lumit_flutter/panels/project_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/folder.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/media_library.dart';
import 'package:lumit_flutter/state/workspace.dart';

import 'frb_test_support.dart';

Finder _key(String key) => find.byKey(ValueKey<String>(key));

/// A tenth of a second of silence for every [tenths].
String _sound(String name, {int tenths = 10}) {
  final dir = Directory.systemTemp.createTempSync('lumit-views');
  addTearDown(() {
    try {
      dir.deleteSync(recursive: true);
    } on FileSystemException {
      // Still open in the engine.
    }
  });
  final samples = Uint8List(800 * tenths)..fillRange(0, 800 * tenths, 128);
  final out = BytesBuilder();
  void ascii(String s) => out.add(s.codeUnits);
  void number(int v, int bytes) =>
      out.add([for (var i = 0; i < bytes; i++) v >> 8 * i & 0xff]);
  ascii('RIFF');
  number(36 + samples.length, 4);
  ascii('WAVEfmt ');
  number(16, 4);
  number(1, 2);
  number(1, 2);
  number(8000, 4);
  number(8000, 4);
  number(1, 2);
  number(8, 2);
  ascii('data');
  number(samples.length, 4);
  out.add(samples);
  return (File('${dir.path}/$name')..writeAsBytesSync(out.takeBytes())).path;
}

class _ThumbnailGate extends BaseHandler {
  Future<void> Function(int)? hold;

  @override
  Future<S> executeNormal<S, E extends Object>(NormalTask<S, E> task) async {
    final result = await super.executeNormal(task);
    if (task.constMeta.debugName == 'footage_reference_thumbnail' &&
        task.argValues[1] == 256) {
      await hold?.call(task.argValues[2] as int);
    }
    return result;
  }
}

void main() {
  final frames = _ThumbnailGate();
  setUpAll(() => initEngineForTests(handler: frames));

  Future<void> show(
      WidgetTester tester, ({LumitState state, LumitUiState uiState}) p,
      {Size size = const Size(640, 760),
      WorkspacePreset workspace = WorkspacePreset.cut,
      TextDirection reads = TextDirection.ltr}) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    if (workspace == WorkspacePreset.cut) {
      p.uiState.workspace.assetBrowser
          .putIfAbsent('project', () => {'size': 60});
    }
    p.uiState.workspace.applyWorkspacePreset(workspace);
    await tester.pumpWidget(hostPanel(
        child: Directionality(
            textDirection: reads, child: ProjectPanelFrb(key: UniqueKey())),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await settleFrb(tester, minRounds: 6);
  }

  Future<void> press(WidgetTester tester, String key) async {
    await tester.tap(_key(key));
    await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 50));
    await settleFrb(tester, minRounds: 3);
  }

  ({
    LumitState state,
    LumitUiState uiState,
    FolderReference day,
    FolderReference inner,
    FootageReference clip,
    FootageReference loose
  }) project() {
    final p = freshProject();
    final project = p.state.project!;
    final day = project.newFolder(name: 'Day');
    final inner = project.newFolder(name: 'Inner', parent: day.internalid);
    project.newComposition(name: 'Scene');
    final clip = project.importFootage(path: _sound('take.wav'));
    ItemReference_Footage(clip).moveToFolder(folder: inner.internalid);
    final loose = project.importFootage(path: _sound('loose.wav', tenths: 5));
    return (
      state: p.state,
      uiState: p.uiState,
      day: day,
      inner: inner,
      clip: clip,
      loose: loose
    );
  }

  testWidgets('both roots stay available when switching sources',
      (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState));
    expect(find.text('Scene'), findsOneWidget);
    await press(tester, 'asset-tab-library');
    expect(_key('library-search'), findsOneWidget);
    await press(tester, 'asset-tab-project');
    expect(find.text('Scene'), findsOneWidget);
  });

  testWidgets('each workspace keeps its own view and shares the place',
      (tester) async {
    final p = project();
    final workspace = p.uiState.workspace;
    Future<void> open(WorkspacePreset preset) async {
      workspace.applyWorkspacePreset(preset);
      await settleFrb(tester, minRounds: 4);
    }

    final list = _key('project-column-header');
    final size = _key('project-sort-size');
    await show(tester, (state: p.state, uiState: p.uiState),
        workspace: WorkspacePreset.edit);
    expect(list, findsOneWidget);
    expect(find.text('Day'), findsOneWidget);
    expect(_key('asset-place-${p.inner.internalid}'), findsNothing);
    void three() =>
        expect(find.text(l10n.projectItemCount(3)), findsOneWidget);
    three();
    await press(tester, 'project-twirl-${p.day.internalid}');
    expect(find.text('Inner'), findsNothing);
    three();
    await press(tester, 'project-twirl-${p.day.internalid}');
    await press(tester, 'project-row-${p.clip.internalid}');
    await tester.drag(_key('asset-size'), const Offset(60, 0));
    await settleFrb(tester);
    expect(list, findsNothing);
    three();

    await open(WorkspacePreset.audio);
    expect(list, findsOneWidget);
    expect(p.uiState.selectedProjectItem.value, isA<ItemReference_Footage>());
    await tester.tapAt(tester.getCenter(size), buttons: kSecondaryMouseButton);
    await settleFrb(tester);
    await tester.tap(find.text(l10n.projectColumnSize).last);
    await settleFrb(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await settleFrb(tester);
    expect(size, findsNothing);
    await press(tester, 'asset-tree');
    expect(_key('asset-place-${p.inner.internalid}'), findsOneWidget);

    await open(WorkspacePreset.colour);
    expect(size, findsOneWidget);
    expect(_key('asset-place-${p.inner.internalid}'), findsNothing);
    await open(WorkspacePreset.edit);
    expect(list, findsNothing);
    await open(WorkspacePreset.audio);
    expect((list.evaluate().length, size.evaluate().length), (1, 0));
    expect(_key('asset-place-${p.inner.internalid}'), findsOneWidget);
    await press(tester, 'asset-place-${p.inner.internalid}');
    await open(WorkspacePreset.colour);
    expect(find.text('take.wav'), findsOneWidget);
    expect(find.text('loose.wav'), findsNothing);
    workspace.resetWorkspaceLayout(WorkspacePreset.edit);
    await settleFrb(tester, minRounds: 4);
    expect(list, findsOneWidget);
  });

  testWidgets('each folder remembers its preview size and selection',
      (tester) async {
    final p = project();
    final ui = (state: p.state, uiState: p.uiState);
    await show(tester, ui);
    await press(tester, 'asset-place-${p.inner.internalid}');
    await tester.drag(_key('asset-size'), const Offset(-85, 0));
    await settleFrb(tester);
    expect(_key('project-column-header'), findsOneWidget);
    await press(tester, 'project-row-${p.clip.internalid}');
    await press(tester, 'asset-tab-library');
    await press(tester, 'asset-tab-project');
    expect(p.uiState.selectedProjectItem.value, isA<ItemReference_Footage>());
    await press(tester, 'asset-all-project');
    expect(_key('project-column-header'), findsNothing);
    await press(tester, 'asset-place-${p.inner.internalid}');
    expect(_key('project-column-header'), findsOneWidget);
    expect(p.uiState.selectedProjectItem.value, isA<ItemReference_Footage>());
  });

  testWidgets('the folders beside the items say where everything is',
      (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState));
    expect(find.text('take.wav'), findsOneWidget,
        reason: 'All media holds what is in folders too');
    expect(find.text('loose.wav'), findsOneWidget);

    await press(tester, 'asset-place-${p.inner.internalid}');
    expect(find.text('take.wav'), findsOneWidget);
    expect(find.text('loose.wav'), findsNothing);

    await press(tester, 'asset-place-~unused');
    expect(find.text('loose.wav'), findsOneWidget);
    expect(find.text('Day'), findsOneWidget, reason: 'in the tree alone');

    await press(tester, 'asset-fold-${p.day.internalid}');
    expect(_key('asset-place-${p.inner.internalid}'), findsNothing);
  });

  testWidgets('pictures show one folder at a time', (tester) async {
    final p = project();
    p.uiState.activePane.value = Panel.project.pane();
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-tree');
    expect(find.text('Day'), findsOneWidget);
    expect(find.text('take.wav'), findsNothing);

    final folder = tester.getCenter(find.text('Day'));
    await tester.tapAt(folder);
    await tester.pump(kDoubleTapMinTime);
    await tester.tapAt(folder);
    await settleFrb(tester);
    expect(find.text('Inner'), findsOneWidget);
    expect(find.text('Scene'), findsNothing);

    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await settleFrb(tester);
    expect(_key('project-row-${p.clip.internalid}'), findsOneWidget,
        reason: 'the arrow keys pick and Enter opens');
  });

  testWidgets('a pin takes you back to its folder and can be removed',
      (tester) async {
    final p = project();
    final ui = (state: p.state, uiState: p.uiState);
    await show(tester, ui);
    await tester.tap(_key('asset-place-${p.day.internalid}'),
        buttons: kMiddleMouseButton);
    await settleFrb(tester);
    final tab = 'asset-pin-project-${p.day.internalid}';
    expect(_key(tab), findsOneWidget);
    await press(tester, tab);
    expect(find.text('Inner'), findsWidgets);
    expect(find.text('Scene'), findsNothing);
    expect(p.uiState.projectPins, ['${p.day.internalid}']);

    await press(tester, 'asset-all-project');
    expect(find.text('Scene'), findsOneWidget);

    await show(tester, ui);
    expect(_key(tab), findsOneWidget, reason: 'it is still pinned next time');
    await press(tester, 'asset-unpin-project-${p.day.internalid}');
    expect(_key(tab), findsNothing);
    expect(p.uiState.projectPins, isEmpty);
    await press(tester, 'asset-pin-button-project-${p.inner.internalid}');
    await press(tester, 'asset-pin-project-${p.inner.internalid}');
    expect(find.text('take.wav'), findsOneWidget);
    expect(find.text('loose.wav'), findsNothing);
    await press(tester, 'asset-unpin-project-${p.inner.internalid}');
    await press(tester, 'asset-fold-${p.day.internalid}');
    expect(_key('asset-place-${p.inner.internalid}'), findsNothing);
  });

  testWidgets('a deleted folder takes its pin with it', (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState));
    await tester.tap(_key('asset-place-${p.day.internalid}'),
        buttons: kMiddleMouseButton);
    await settleFrb(tester);
    ItemReference_Folder(p.day).delete();
    p.state.notifyDocumentChanged();
    await settleFrb(tester, minRounds: 8);
    expect(_key('asset-pin-project-${p.day.internalid}'), findsNothing);
    expect(find.text('Scene'), findsOneWidget);
  });

  testWidgets('a sideways drag along a filmstrip marks the part to bring in',
      (tester) async {
    final p = freshProject();
    final clip = p.state.project!.importFootage(path: _sound('long.wav'));
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-view-strips');
    await settleFrb(tester,
        until: () => find.text('00:01').evaluate().isNotEmpty);
    final row = _key('project-row-${clip.internalid}');
    var box = tester.getRect(row);
    Future<void> drag(double from, double to) async {
      final pointer = await tester.startGesture(
          Offset(box.left + box.width * from, box.top + 15),
          kind: PointerDeviceKind.mouse);
      for (var i = 1; i <= 8; i++) {
        await pointer.moveTo(Offset(
            box.left + box.width * (from + (to - from) * i / 8), box.top + 15));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await pointer.up();
      await settleFrb(tester);
    }

    double at(dynamic t) => t.num / t.den;
    await drag(.25, .75);
    var trim = clip.trim();
    expect(at(trim.trimIn), closeTo(.25, .03));
    expect(at(trim.trimOut), closeTo(.75, .03));

    p.uiState.openFootageView(clip);
    await settleFrb(tester,
        until: () => p.uiState.sourceView?.sourceOut != null);
    final source = p.uiState.sourceView!;
    expect(source.sourceIn, (at(trim.trimIn) * 30).round());
    expect(source.sourceOut, (at(trim.trimOut) * 30).round() - 1);
    final frames = source.sourceOut! + 1 - source.sourceIn!;
    expect(p.uiState.footageFramesHere(clip),
        (frames * p.uiState.model.fps / 30).round());
    await drag(at(trim.trimOut), .9);
    trim = clip.trim();
    expect(at(trim.trimIn), closeTo(.25, .03), reason: 'the other end stays');
    expect(at(trim.trimOut), closeTo(.9, .03));

    expect(source.sourceOut, 26);
    p.state.project!.undo();
    expect(at(clip.trim().trimOut), closeTo(.75, .03));
    await settleFrb(tester);
    await press(tester, 'asset-view-strips');
    await press(tester, 'project-row-${clip.internalid}');
    box = tester.getRect(_key('asset-selected-strip')).deflate(8);
    await drag(at(clip.trim().trimIn), .1);
    expect(at(clip.trim().trimIn), closeTo(.1, .03));
    expect(at(clip.trim().trimOut), closeTo(.75, .03));
    p.uiState.setSourceRegion(source, start: 9, end: 15);
    await settleFrb(tester);
    final handle = tester.getCenter(find.descendant(
        of: _key('asset-selected-strip'), matching: _key('ctl-region-end')));
    expect((handle.dx - box.left) / box.width, closeTo(.5, .015));
    final replace = await tester.startGesture(
        Offset(box.left + box.width * .4, box.top + 15),
        buttons: kSecondaryMouseButton,
        kind: PointerDeviceKind.mouse);
    await replace.moveBy(Offset(box.width * .4, 0));
    await replace.up();
    await settleFrb(tester);
    expect((source.sourceIn, source.sourceOut), (12, 23));
    await press(tester, 'asset-clear-range');
    expect(clip.trim().trimIn, isNull);
    expect(clip.trim().trimOut, isNull);
  });

  testWidgets('a moving pointer shows decoded pictures before the next seek',
      (tester) async {
    final p = freshProject();
    final clip = p.state.project!.importFootage(
        path: File('../web/src/assets/projects/stack.mp4').absolute.path);
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'project-row-${clip.internalid}');
    final strip = _key('asset-selected-strip');
    final play = _key('project-preview-play');
    await settleFrb(tester, until: () => play.evaluate().isNotEmpty);
    final box = tester.getRect(strip).deflate(12);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: Offset.zero);
    final first = Completer<void>();
    final next = Completer<void>();
    final requests = <int>[];
    frames.hold = (at) {
      requests.add(at);
      return requests.length == 1 ? first.future : next.future;
    };
    addTearDown(() {
      frames.hold = null;
      if (!first.isCompleted) first.complete();
      if (!next.isCompleted) next.complete();
    });
    Future<void> move(double fraction) async {
      await mouse.moveTo(Offset(box.left + box.width * fraction, box.top + 12));
      await tester.pump();
    }

    bool painted() {
      final pictures = find.descendant(
          of: strip, matching: find.byType(CustomPaint));
      for (final picture in tester.widgetList<CustomPaint>(pictures)) {
        final canvas = TestRecordingCanvas();
        picture.painter?.paint(canvas, tester.getSize(find.byWidget(picture)));
        for (final call in canvas.invocations) {
          final op = call.invocation;
          if (op.memberName == #drawImageRect) {
            final image = op.positionalArguments.first as ui.Image;
            if (image.width == 256 || image.height == 256) return true;
          }
        }
      }
      return false;
    }

    await move(.2);
    await settleFrb(tester, until: () => requests.isNotEmpty);
    await move(.4);
    await move(.8);
    expect(requests, hasLength(1));
    first.complete();
    await settleFrb(tester, until: () => requests.length == 2);
    expect(requests.last, greaterThan(requests.first));
    expect(painted(), isTrue);
    await mouse.removePointer();
    next.complete();
    await settleFrb(tester);
    expect(painted(), isFalse);
  });

  testWidgets('Project video playback yields to Source and a new selection',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final clip = project.importFootage(
        path: File('../web/src/assets/projects/stack.mp4').absolute.path);
    final sound = project.importFootage(path: _sound('take.wav'));
    final comp = project.newComposition(name: 'Scene');
    comp.addFootageLayer(footage: sound);
    p.uiState
      ..setSelectedComp(comp)
      ..model.refresh()
      ..setSelection(comp.getLayers());
    final previews = PresetPreviews(p.uiState);
    addTearDown(previews.dispose);
    await show(tester, (state: p.state, uiState: p.uiState));
    final play = _key('project-preview-play');
    await press(tester, 'project-row-${clip.internalid}');
    await settleFrb(tester, until: () => play.evaluate().isNotEmpty);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: tester.getCenter(play));
    await tester.pump();
    await tester.tap(play);
    await tester.pump(const Duration(milliseconds: 100));
    expect(p.uiState.stopAudioPreview, isNotNull);
    await mouse.removePointer();
    await tester.pump();
    expect(p.uiState.stopAudioPreview, isNotNull);
    p.uiState.openFootageView(clip);
    await tester.pump();
    expect(p.uiState.stopAudioPreview, isNull);
    await tester.tap(play);
    await tester.pump();
    expect(p.uiState.stopAudioPreview, isNotNull);
    await press(tester, 'project-row-${sound.internalid}');
    expect(p.uiState.stopAudioPreview, isNull);
    await settleFrb(tester, until: () => play.evaluate().isNotEmpty);
    await tester.tap(play);
    await tester.pump();
    expect(p.uiState.stopAudioPreview, isNotNull);
    final audition = Object();
    previews.audition(
        audition, const LibraryPreset('Dry', 'dry', PresetKind.audio),
        processed: false);
    await tester.pump();
    expect(previews.owns(audition), isTrue);
    await tester.tap(play);
    await tester.pump();
    expect(previews.owns(audition), isFalse);
    expect(p.uiState.stopAudioPreview, isNotNull);
    await tester.tap(play);
    await tester.pump();
    expect(p.uiState.stopAudioPreview, isNull);
  });

  testWidgets('Play keeps clear of the time in a right-to-left language',
      (tester) async {
    final p = freshProject();
    final clip = p.state.project!.importFootage(path: _sound('take.wav'));
    await show(tester, p, reads: TextDirection.rtl);
    await press(tester, 'project-row-${clip.internalid}');
    final play = _key('project-preview-play');
    await settleFrb(tester, until: () => play.evaluate().isNotEmpty);
    final strip = tester.getRect(_key('asset-selected-strip'));
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: Offset.zero);
    await mouse.moveTo(strip.center);
    await tester.pump();
    final time = find.descendant(
        of: _key('asset-selected-strip'), matching: find.text('00:00'));
    expect(time, findsWidgets);
    for (final at in time.evaluate()) {
      final box = tester.getRect(find.byWidget(at.widget));
      expect(tester.getRect(play).overlaps(box), isFalse);
    }
    expect(tester.getRect(play).center.dx, lessThan(strip.center.dx));
    await mouse.removePointer();
  });

  testWidgets('a narrow panel puts the folders in a menu', (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState),
        size: const Size(280, 600));
    await press(tester, 'asset-tree');
    await press(tester, 'asset-place-${p.inner.internalid}');
    expect(_key('project-row-${p.clip.internalid}'), findsOneWidget);
    expect(_key('project-row-${p.loose.internalid}'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a picture being read again can go before it lands',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    comp.addSolidLayer();
    await show(tester, (state: p.state, uiState: p.uiState));
    final picture = find.byWidgetPredicate((w) =>
        w is CustomPaint &&
        w.painter is AssetFramePainter &&
        (w.painter! as AssetFramePainter).picture != null);
    await settleFrb(tester, until: () => picture.evaluate().isNotEmpty);
    expect(picture, findsOneWidget);
    comp.getLayers().single.rename(name: 'Sky');
    await settleFrb(tester);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpWidget(const SizedBox());
    await settleFrb(tester);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a folder in the Library list opens where it stands',
      (tester) async {
    final p = freshProject();
    final home = Directory.systemTemp.createTempSync('lumit-lib');
    Workspace.libraryHome = home.path;
    addTearDown(() => Workspace.libraryHome = null);
    await tester.runAsync(() async {
      final lib = MediaLibrary.current;
      await lib.ready;
      await lib.add([
        LibraryAsset('loops', 'Loops', AssetKind.folder),
        LibraryAsset('night', 'Night', AssetKind.folder, parent: 'loops'),
        LibraryAsset('rain', 'Rain', AssetKind.media,
            path: _sound('rain.wav'), parent: 'night'),
        LibraryAsset('hum', 'Hum', AssetKind.media, path: _sound('hum.wav')),
      ]);
    });
    p.uiState.activePane.value = Panel.project.pane();
    await show(tester, (state: p.state, uiState: p.uiState),
        workspace: WorkspacePreset.edit);
    await press(tester, 'asset-tab-library');
    Offset at(String name) => tester.getTopLeft(find.text(name));
    expect(at('Loops').dx, lessThan(at('Night').dx));
    expect(at('Night').dy, lessThan(at('Rain').dy));
    expect(at('Rain').dy, lessThan(at('Hum').dy));
    await press(tester, 'library-twirl-loops');
    expect(find.text('Night'), findsNothing);
    expect(find.text('Rain'), findsNothing);
    expect(find.text('Hum'), findsOneWidget);
    await press(tester, 'library-twirl-loops');
    expect(find.text('Rain'), findsOneWidget);
    expect(find.text(l10n.projectItemCount(2)), findsOneWidget);
    await tester.tap(find.text('Loops'));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
    await settleFrb(tester);
    expect(find.text('Night'), findsNothing);
    expect(find.text(l10n.projectItemCount(2)), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await settleFrb(tester);
    Future<void> slip(String name, Offset by) async {
      final hand = await tester.startGesture(tester.getCenter(find.text(name)),
          kind: PointerDeviceKind.mouse);
      await hand.moveBy(by / 2);
      await hand.moveBy(by / 2);
      await tester.pump();
      await tester.runAsync(hand.up);
      await settleFrb(tester);
    }

    final lib = MediaLibrary.current;
    String parent(String id) => lib.entries[id]!.parent;
    var written = false;
    lib.addListener(() => written = true);
    await slip('Rain', const Offset(4, 3));
    await slip('Night', const Offset(4, 3));
    await slip('Hum', at('Rain') - at('Hum'));
    await settleFrb(tester, until: () => written);
    expect((parent('rain'), parent('night'), parent('hum')),
        ('night', 'loops', 'night'));
    await tester.drag(_key('asset-size'), const Offset(60, 0));
    await settleFrb(tester);
    expect(find.text('Loops'), findsOneWidget);
    expect(find.text('Rain'), findsNothing);
    expect(find.text(l10n.projectItemCount(2)), findsOneWidget);
  });

  testWidgets('Library sorts, and a marked part goes with the clip',
      (tester) async {
    final p = freshProject();
    final home = Directory.systemTemp.createTempSync('lumit-lib');
    Workspace.libraryHome = home.path;
    addTearDown(() => Workspace.libraryHome = null);
    final path = _sound('music.wav');
    await tester.runAsync(() async {
      final lib = MediaLibrary.current;
      await lib.ready;
      await lib.add([
        LibraryAsset('b', 'Bravo', AssetKind.media, path: path),
        LibraryAsset('a', 'Alpha', AssetKind.media, path: _sound('fx.wav')),
      ]);
    });
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-tab-library');
    await tester.drag(_key('asset-size'), const Offset(-85, 0));
    await settleFrb(tester);
    double top(String name) => tester.getTopLeft(find.text(name)).dy;
    expect(top('Alpha'), lessThan(top('Bravo')));
    await press(tester, 'asset-sort');
    await tester.tap(find.text(l10n.assetsDescending));
    await settleFrb(tester);
    expect(top('Alpha'), greaterThan(top('Bravo')));
    final lib = MediaLibrary.current;
    await tester.runAsync(
        () => p.uiState.previewLibraryAsset('Bravo', path, package: false));
    await settleFrb(tester);
    final source = p.uiState.sourceView!;
    final facts = source.library!.facts;
    lib.mark(path, LumitUiState.sourceTrim(facts, 3, 21));
    expect((source.sourceIn, source.sourceOut), (3, 20));
    p.uiState.setSourceRegion(source, start: 5, end: 15);
    expect(lib.marks[path], LumitUiState.sourceTrim(facts, 5, 15));
    p.uiState.clearSourceView(source);
    await tester.runAsync(
        () => p.uiState.previewLibraryAsset('Bravo', path, package: false));
    await settleFrb(tester);
    final reopened = p.uiState.sourceView!;
    expect((reopened.sourceIn, reopened.sourceOut), (5, 14));
    p.uiState.clearSourceMarks(reopened);
    expect(lib.marks.containsKey(path), isFalse);
    expect(p.state.project!.getItems(), isEmpty);
  });
}
