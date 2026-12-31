// Reopening a project puts the user back where they were: the comps that were
// on the tab strip, the one that was fronted, the frame the playhead sat on and
// the layer that was selected.
//
// It lives in the workspace store, keyed by the project's path, and a copy of
// it goes into the `.lum`'s `ui_state` at each save so a project handed to
// someone else opens the way its author left it (docs/07 §1.5). The local
// record is the one that answers when there is one. So the round trip worth
// testing is store-out, store-in across a real save and a real open, with the
// engine handing back a genuinely reloaded document whose references are new
// objects carrying the old ids.
//
// `openProject` clears the engine's project registry, which is why this file
// stands alone: every reference an earlier test held would die in it.

@Tags(['opens-project'])
library;

import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/workspace.dart';

import 'frb_test_support.dart';

String layoutOf(Workspace workspace) => jsonEncode(workspace.dock.toJson());

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a reopened project comes back where it was left',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-session');
    final path = '${dir.path}/session.lum';
    final workspace = Workspace();

    final state = LumitState()..newProject();
    final ui = LumitUiState(state, workspace: workspace);
    settleProgressOf(ui);
    final project = state.project!;
    final scene = project.newComposition(name: 'Scene');
    final titles = project.newComposition(name: 'Titles');
    final layer = scene.addSolidLayer();

    var saved = false;
    // Waited on by the save finishing, not by the file turning up: a file
    // exists from the moment it is created, which is before it holds a
    // project, and a slow machine would open the half-written one.
    project.save(path: path).then((_) => saved = true);
    await settleFrb(tester, until: () => saved);
    expect(File(path).existsSync(), isTrue, reason: 'nothing to reopen');

    ui.setSelectedComp(titles);
    ui.setSelectedComp(scene);
    ui.setSelection([layer]);
    ui.playheadFrame.value = 12;
    workspace.applyWorkspacePreset(WorkspacePreset.edit);
    groupOf(workspace.dock, Panel.align.pane())!.stacked = false;
    workspace.dock.shares[0] = 0.31;
    ui.folds.foldedGroups.add('a-group');
    final arranged = layoutOf(workspace);
    SavedSession? onFile() => (Workspace()..load()).sessionFor(path);
    ui.rememberSession();
    await tester.pump(const Duration(seconds: 1));
    await settleFrb(tester, until: () => onFile() != null);
    expect(onFile()?.preset, 'edit');
    expect(onFile()?.folds?['folded_groups'], ['a-group']);
    ui.playheadFrame.value = 19;

    state.newProject();
    expect(onFile()?.frame, 19, reason: 'leaving it writes at once');
    expect(ui.openComps, isEmpty, reason: 'a new project starts on nothing');
    expect(ui.selectedComp, isNull);
    workspace.applyWorkspacePreset(WorkspacePreset.colour);
    expect(layoutOf(workspace), isNot(arranged));

    // **Load-bearing.** Every panel that draws a comp tab or a menu of comps
    // reads this, so in a running application the cached list is always warm
    // when a project is opened — and a restore that asks it which comps exist
    // gets the *previous* project's answer unless adopting one clears it.
    // Without this line the test opens with a cold cache, which is the one
    // state the application is never in.
    state.comps();

    // Not awaited: reading a document is an async frb call whose continuation
    // only lands on the real event-loop turns settleFrb provides. What is
    // waited for is the *adoption* — `opening` also covers the first frame,
    // which may or may not have landed by the time this test is over.
    final adopted = state.project;
    state.openProject(path);
    await settleFrb(tester, until: () => !identical(state.project, adopted));

    expect(layoutOf(workspace), arranged,
        reason: 'the panels came back where this project had them');
    expect(workspace.activePreset, WorkspacePreset.edit);
    expect(ui.folds.foldedGroups, {'a-group'});
    expect(ui.openComps, hasLength(2));
    expect(ui.selectedComp?.internalid, scene.internalid);
    expect(ui.playheadFrame.value, 19);
    expect(ui.selectedLayer.value?.internallayerId, layer.internallayerId,
        reason: 'the selected layer came back with the comp');
    expect(workspace.recentProjects, contains(path));
  });

  testWidgets('a project from someone else gives the panels back',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-shared');
    final path = '${dir.path}/shared.lum';
    final workspace = Workspace();
    final state = LumitState()..newProject();
    final ui = LumitUiState(state, workspace: workspace);
    settleProgressOf(ui);

    workspace.applyWorkspacePreset(WorkspacePreset.edit);
    workspace.dock.shares[0] = 0.31;
    final theirs = layoutOf(workspace);
    state.project!.setUiState(uiState: ui.sessionJson());
    var saved = false;
    state.project!.save(path: path).then((_) => saved = true);
    await settleFrb(tester, until: () => saved);
    state.newProject();
    workspace.sessions.remove(path);

    groupOf(workspace.dock, Panel.align.pane())!.stacked = false;
    workspace.dock.shares[0] = 0.22;
    ui.saveLayout();
    final mine = layoutOf(workspace);

    for (var visit = 0; visit < 2; visit++) {
      final adopted = state.project;
      state.openProject(path);
      await settleFrb(tester, until: () => !identical(state.project, adopted));
      expect(layoutOf(workspace), theirs, reason: 'visit $visit');
      ui.saveLayout();
      state.newProject();
      expect(layoutOf(workspace), mine, reason: 'visit $visit');
    }
    workspace.applyWorkspacePreset(WorkspacePreset.nodes);
    workspace.applyWorkspacePreset(WorkspacePreset.edit);
    expect(layoutOf(workspace), mine);

    Future<void> open() async {
      final adopted = state.project;
      state.openProject(path);
      await settleFrb(tester, until: () => !identical(state.project, adopted));
    }

    await open();
    final had = panelVisible(workspace.dock, Panel.notes);
    togglePanel(ui, Panel.notes);
    state.newProject();
    expect(layoutOf(workspace), mine);
    await open();
    expect(panelVisible(workspace.dock, Panel.notes), !had,
        reason: 'a panel shown or hidden stays with their project');
    state.newProject();

    const channel = MethodChannel('lumit/window');
    final messenger = tester.binding.defaultBinaryMessenger;
    var widths = [1920.0];
    messenger.setMockMethodCallHandler(
        channel,
        (call) async => call.method != 'displays'
            ? null
            : [
                for (final (i, w) in widths.indexed)
                  {
                    'bounds': [i * 1920.0, 0.0, w, 1080.0],
                    'primary': i == 0,
                  },
              ]);
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    Future<void> plug(List<double> displays) async {
      widths = displays;
      await ui.refreshDisplays();
    }

    await plug([1920, 2560, 1280]);
    final third = ui.displays.value.last.bounds;
    ui.setVideoMonitor(third);
    await ui.toggleVideoMonitor();
    await ui.refreshDisplays();
    expect(ui.videoMonitor.value, isNull);
    await ui.toggleVideoMonitor();
    expect(ui.videoMonitor.value, third);
    ui.setVideoMonitor(null);

    await plug([1920, 2560]);
    setPanelVisible(workspace.dock, Panel.notes, true);
    floatPane(workspace.dock, Panel.notes.pane());
    ui.saveLayout();
    final desk = layoutOf(workspace);
    await plug([1920]);
    dockAllWindows(workspace.dock);
    workspace.dock.shares[0] = 0.27;
    ui.saveLayout();
    final laptop = layoutOf(workspace);

    await open();
    final shown = layoutOf(workspace);
    await plug([1920, 2560]);
    expect(layoutOf(workspace), shown);
    ui.saveLayout();
    await plug([1920]);
    ui.saveLayout();
    await plug([1920, 2560]);
    state.newProject();
    expect(layoutOf(workspace), desk);
    await plug([1920]);
    expect(layoutOf(workspace), laptop);

    void leaveAndComeBack() => workspace
      ..applyWorkspacePreset(WorkspacePreset.nodes)
      ..applyWorkspacePreset(WorkspacePreset.edit);
    leaveAndComeBack();
    expect(layoutOf(workspace), laptop);
    await plug([1920, 2560]);
    leaveAndComeBack();
    expect(layoutOf(workspace), desk);
    await plug([1920]);
    await open();
    await plug([1920, 2560]);
    workspace.applyWorkspacePreset(WorkspacePreset.edit);
    expect(layoutOf(workspace), desk,
        reason: 'the workspace chosen is the one for these displays');
    await plug([1920]);
    expect(layoutOf(workspace), laptop,
        reason: 'their layout for these displays went with the choice');

    state.newProject();
    workspace.sessions.remove(path);
    await open();
    expect(workspace.borrowed, isTrue);
    ui.saveLayout();
    await plug([1920, 2560]);
    workspace.saveWorkspaceAs('Theirs');
    ui.saveLayout();
    await plug([1920]);
    ui.saveLayout();
    state.newProject();
    String placed(String layout) => Workspace.placedPanels(jsonDecode(layout));
    expect(placed(layoutOf(workspace)), placed(laptop));
    await plug([1920, 2560]);
    expect(placed(layoutOf(workspace)), placed(desk));
  });

  testWidgets('a named workspace and docked layouts keep to their displays',
      (tester) async {
    final workspace = Workspace()..applyWorkspacePreset(WorkspacePreset.edit);
    DockSplit sized(double share) =>
        presetLayout(WorkspacePreset.edit)..shares[0] = share;
    workspace.dock = sized(0.31);
    workspace.saveWorkspaceAs('Mine');
    final filed = jsonEncode(workspace.userWorkspaces.single.dock);
    workspace.borrowDock(sized(0.22), saved: 'edit');
    final theirs = layoutOf(workspace);
    workspace.showOwnDock(sized(0.27));
    expect(layoutOf(workspace), theirs);
    expect(jsonEncode(workspace.ownDock), jsonEncode(sized(0.27).toJson()));
    workspace.giveBackDock();
    expect(layoutOf(workspace), jsonEncode(sized(0.27).toJson()));
    expect(workspace.activeUserWorkspace, 'Mine');
    expect(jsonEncode(workspace.userWorkspaces.single.dock), filed);
  });

  /// Opening a **Precomp layer** is the exception: it enters the nested comp
  /// at the moment that layer is showing, which the engine maps through the
  /// layer's start offset and Retime.
  testWidgets('a precomp opens on the frame the layer is showing',
      (tester) async {
    final state = LumitState()..newProject();
    final ui = LumitUiState(state, workspace: Workspace());
    settleProgressOf(ui);
    final project = state.project!;
    final outer = project.newComposition(name: 'Outer');
    final inner = project.newComposition(name: 'Inner');
    final layer = outer.addPrecompLayer(comp: inner);

    ui.setSelectedComp(outer);
    ui.playheadFrame.value = 30;
    ui.openNestedComp(layer, inner);
    expect(ui.selectedComp?.internalid, inner.internalid);
    expect(ui.playheadFrame.value, 30,
        reason: 'an unmoved, unretimed precomp maps frame for frame');

    ui.setSelectedComp(outer);
    ui.playheadFrame.value = outer.durationFrames() - 1;
    ui.openNestedComp(layer, inner);
    expect(ui.playheadFrame.value, inner.durationFrames() - 1);
  });

  testWidgets('a session naming things that have gone falls back quietly',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-session-stale');
    final path = '${dir.path}/stale.lum';
    final workspace = Workspace();

    final state = LumitState()..newProject();
    final ui = LumitUiState(state, workspace: workspace);
    settleProgressOf(ui);
    state.project!.newComposition(name: 'Scene');
    var saved = false;
    state.project!.save(path: path).then((_) => saved = true);
    await settleFrb(tester, until: () => saved);
    state.newProject();

    workspace.rememberSession(
      path,
      const SavedSession(
        openComps: ['00000000-0000-0000-0000-0000000000aa'],
        activeComp: '00000000-0000-0000-0000-0000000000aa',
        frame: 7,
        selectedLayer: '00000000-0000-0000-0000-0000000000bb',
      ),
    );

    final adopted = state.project;
    state.openProject(path);
    await settleFrb(tester, until: () => !identical(state.project, adopted));

    expect(ui.openComps, isEmpty, reason: 'a comp that is gone opens no tab');
    expect(ui.selectedComp, isNull);
    expect(ui.selectedLayer.value, isNull);
    expect(ui.playheadFrame.value, 7, reason: 'the frame is still the frame');
  });

  testWidgets('two copies of one project each go back to their own workspace',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-template-copies');
    final one = '${dir.path}/one.lum', two = '${dir.path}/two.lum';
    final workspace = Workspace();
    final state = LumitState()..newProject();
    final ui = LumitUiState(state, workspace: workspace);
    settleProgressOf(ui);
    final scene = state.project!.newComposition(name: 'Scene');
    final id = scene.internalid.toString();
    var saved = false;
    state.project!.save(path: one).then((_) => saved = true);
    await settleFrb(tester, until: () => saved);
    File(one).copySync(two);
    state.newProject();

    Future<void> open(String path) async {
      final adopted = state.project;
      state.openProject(path);
      await settleFrb(tester, until: () => !identical(state.project, adopted));
      ui.setSelectedComp(state.comps().single.$1);
    }

    await open(one);
    workspace.applyWorkspacePreset(WorkspacePreset.colour);
    await open(two);
    expect(ui.selectedComp?.internalid.toString(), id);
    workspace.applyWorkspacePreset(WorkspacePreset.nodes);
    workspace.applyWorkspacePreset(WorkspacePreset.export);
    expect(workspace.compWorkspace(id, nle: false).preset,
        WorkspacePreset.nodes);

    await open(one);
    workspace.applyWorkspacePreset(WorkspacePreset.export);
    expect(workspace.compWorkspace(id, nle: false).preset,
        WorkspacePreset.colour);
    await open(two);
    expect(workspace.compWorkspace(id, nle: false).preset,
        WorkspacePreset.nodes);
    workspace.applyWorkspacePreset(WorkspacePreset.edit);
    await settleFrb(tester);
  });

  /// **Laying the panels out costs nothing.** Putting an arrangement back is
  /// furniture, not work: it goes through no op, so a project just opened reads
  /// as saved and closing it asks nobody to save anything. The blob is read on
  /// the way in and written only on the way out, at the save that asked for it.
  testWidgets('opening a project does not dirty it', (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-session-clean');
    final path = '${dir.path}/clean.lum';

    final author = Workspace();
    final authorState = LumitState()..newProject();
    final authorUi = LumitUiState(authorState, workspace: author);
    settleProgressOf(authorUi);
    final scene = authorState.project!.newComposition(name: 'Scene');
    authorUi.setSelectedComp(scene);
    authorUi.playheadFrame.value = 9;
    author.dock.shares[0] = 0.23;

    var saved = false;
    saveProjectFrb(authorState, authorUi, picker: () async => path)
        .then((_) => saved = true);
    await settleFrb(tester, until: () => saved);
    expect(authorState.project!.isDirty(), isFalse,
        reason: 'recording the arrangement is not an edit');

    final other = Workspace();
    final otherState = LumitState()..newProject();
    final otherUi = LumitUiState(otherState, workspace: other);
    settleProgressOf(otherUi);
    expect(other.sessionFor(path), isNull, reason: 'never opened here');

    final adopted = otherState.project;
    otherState.openProject(path);
    await settleFrb(tester,
        until: () => !identical(otherState.project, adopted));

    expect(layoutOf(other), jsonEncode(author.dock.toJson()),
        reason: 'the panels really were laid out from the file');
    expect(otherUi.selectedComp?.internalid, scene.internalid);
    expect(otherState.project!.isDirty(), isFalse,
        reason: 'opening it changed nothing to save');
  });
}
