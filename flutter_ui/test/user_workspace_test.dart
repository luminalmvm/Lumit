// The user's own workspaces (docs/07 §1.4, item 7.19): saving the arrangement
// on screen under a name, renaming it, deleting it, sending it to somebody, and
// reaching it from the strip or from `Alt+Shift+1…9`.
//
// The store is a folder of files beside the settings, so every test here writes
// into a scratch folder of its own and reads it back with a second `Workspace` —
// which is the round trip that matters: what a user saves today has to still be
// there after a restart.

import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// A settings file of this test's own: saving a workspace writes beside it, and
/// the real store is machine state a test must not reach.
String _scratchStore(String name) =>
    '${Directory.systemTemp.path}${Platform.pathSeparator}'
    'lumit-test-$name${Platform.pathSeparator}workspace.json';

Workspace _workspace(String name) {
  Workspace.storeOverride = _scratchStore(name);
  addTearDown(() => Workspace.storeOverride = null);
  final dir = Workspace.userWorkspaceDir();
  if (dir.existsSync()) dir.deleteSync(recursive: true);
  return Workspace();
}

Workspace _reopened() => Workspace()..loadUserWorkspaces();

void main() {
  test('closing during a save keeps the final layout and another window’s edits',
      () async {
    final home = Directory.systemTemp.createTempSync('workspace-writing-');
    Workspace.storeOverride = '${home.path}${Platform.pathSeparator}workspace.json';
    addTearDown(() {
      Workspace.storeOverride = null;
      home.deleteSync(recursive: true);
    });

    final editor = Workspace.open();
    final other = Workspace.open();
    editor.applyWorkspacePreset(WorkspacePreset.edit);
    await Future<void>.delayed(Duration.zero);
    editor.applyWorkspacePreset(WorkspacePreset.audio);
    editor.applyWorkspacePreset(WorkspacePreset.cut);
    await editor.save();
    other.paletteRecents.add('Undo');
    await other.save();

    final restored = Workspace()..load();
    expect(restored.activePreset, WorkspacePreset.cut);
    expect(restored.paletteRecents, contains('Undo'));
  });

  test('a layout is kept where its lock cannot be taken', () async {
    final home = Directory.systemTemp.createTempSync('workspace-unlocked-');
    Workspace.storeOverride = '${home.path}${Platform.pathSeparator}workspace.json';
    addTearDown(() {
      Workspace.storeOverride = null;
      home.deleteSync(recursive: true);
    });
    Directory('${Workspace.storeOverride}.lock').createSync();

    final editor = Workspace.open()..applyWorkspacePreset(WorkspacePreset.cut);
    await editor.save();

    expect((Workspace()..load()).activePreset, WorkspacePreset.cut);
  });

  test('Cut retains reordered panels across page switches and reopening', () {
    final w = _workspace('cut-reopen')..applyWorkspacePreset(WorkspacePreset.cut);
    setPanelVisible(w.dock, Panel.captions, true);
    final captions = panesIn(w.dock).firstWhere((p) => p.panel == Panel.captions);
    final transcript = panesIn(w.dock).firstWhere((p) => p.panel == Panel.transcript);
    movePanel(w.dock, captions, transcript, DropPosition.stack, afterTab: false);
    final order = groupOf(w.dock, transcript)!.children.map((c) => c.id).toList();
    expect(order.indexOf(captions), order.indexOf(transcript) - 1);
    w.applyWorkspacePreset(WorkspacePreset.edit);
    final next = Workspace()..applyJson(w.toJson());
    next.applyWorkspacePreset(WorkspacePreset.cut);
    expect(groupOf(next.dock, transcript)!.children.map((c) => c.id), order);
    next.moveWorkspace(next.workspaceTabs.first, next.workspaceTabs.last);
    next.applyWorkspacePreset(WorkspacePreset.edit);
    setPanelVisible(next.dock, Panel.transcript, true);
    next.resetWorkspaceLayout(WorkspacePreset.cut);
    expect(panelVisible(next.dock, Panel.captions), false);
    final restored = Workspace()..applyJson(next.toJson());
    expect(restored.workspaceTabs.last.preset, WorkspacePreset.edit);
    expect(restored.switchToWorkspaceSlot(restored.workspaceTabs.length), isTrue);
    expect(panelVisible(restored.dock, Panel.transcript), isTrue);
    restored.applyWorkspacePreset(WorkspacePreset.cut);
    expect(panelVisible(restored.dock, Panel.captions), isFalse);
  });

  group('saving one of the user\'s own', () {
    test('a saved workspace survives a restart', () {
      final w = _workspace('user-workspace-roundtrip');
      w.applyWorkspacePreset(WorkspacePreset.colour);
      final name = w.saveWorkspaceAs('Grading');

      expect(name, 'Grading');
      expect(w.activeUserWorkspace, 'Grading',
          reason: 'saving switches to what was just saved');
      expect(w.activePreset, isNull,
          reason: 'the strip ticks the new name, not the preset it came from');

      final next = _reopened();
      expect(next.userWorkspaces.map((s) => s.name), ['Grading']);
      next.applyUserWorkspace('Grading');
      expect(
          panelsIn(next.dock), panelsIn(presetLayout(WorkspacePreset.colour)),
          reason: 'the arrangement is what was saved, not the default');
    });

    /// The name is the identity — the strip shows it and the store files by
    /// it — so a second save under a taken name is numbered rather than
    /// silently overwriting somebody's arrangement.
    test('a taken name is numbered rather than overwritten', () {
      final w = _workspace('user-workspace-taken');
      w.saveWorkspaceAs('Mine');
      w.applyWorkspacePreset(WorkspacePreset.audio);
      final second = w.saveWorkspaceAs('Mine');

      expect(second, 'Mine 2');
      expect(w.userWorkspaces.length, 2);
      expect(_reopened().userWorkspaces.map((s) => s.name), ['Mine', 'Mine 2']);

      expect(w.saveWorkspaceAs('mine'), 'mine 3');
      expect(w.renameUserWorkspace('Mine', 'MINE'), 'MINE');
      expect(_reopened().userWorkspaces.map((s) => s.name),
          ['MINE', 'Mine 2', 'mine 3']);
    });

    test('a failed change of capitals keeps the saved workspace', () {
      final w = _workspace('user-workspace-rename');
      w.saveWorkspaceAs('Mine');
      Directory('${Workspace.userWorkspaceFile('MINE').path}.$pid.next').createSync();
      expect(w.renameUserWorkspace('Mine', 'MINE'), 'Mine');
      expect(w.activeUserWorkspace, 'Mine');
      expect(_reopened().userWorkspaces.single.name, 'Mine');
    });
  });

  test('a rearranged preset survives a restart, and is still the one in use',
      () {
    final w = _workspace('preset-restart')
      ..applyWorkspacePreset(WorkspacePreset.edit);
    DockTabs side(Workspace w) => groupOf(w.dock, Panel.align.pane())!;
    side(w)
      ..setOpen(Panel.align.pane(), true)
      ..setOpen(Panel.easing.pane(), true, keepOthers: true);
    w.save();

    final stacked = Workspace()..load();
    expect(side(stacked).solo, isTrue);
    expect(side(stacked).open, {Panel.align.pane(), Panel.easing.pane()});
    expect(stacked.activePreset, WorkspacePreset.edit);

    side(stacked).stacked = false;
    stacked.save();
    final tabs = Workspace()..load();
    expect(side(tabs).stacked, isFalse);
    expect(tabs.activePreset, WorkspacePreset.edit);

    groupOf(tabs.dock, Panel.project.pane())!
      ..stacked = true
      ..solo = true
      ..setOpen(Panel.properties.pane(), true);
    tabs.save();
    final folded = Workspace()..load();
    expect(groupOf(folded.dock, Panel.project.pane())!.open,
        {Panel.properties.pane()});
  });

  test('choosing a preset brings back the user\'s version until it is reset',
      () {
    final w = _workspace('preset-kept')
      ..applyWorkspacePreset(WorkspacePreset.edit);
    bool stacked(Workspace w) => groupOf(w.dock, Panel.align.pane())!.stacked;
    groupOf(w.dock, Panel.align.pane())!.stacked = false;
    w.applyWorkspacePreset(WorkspacePreset.edit);
    expect(stacked(w), isFalse);
    w.applyWorkspacePreset(WorkspacePreset.nodes);

    final next = Workspace()..load();
    expect(next.activePreset, WorkspacePreset.nodes);
    next.applyWorkspacePreset(WorkspacePreset.edit);
    expect(stacked(next), isFalse);

    final old = next.toJson()
      ..remove('preset')
      ..remove('preset_docks');
    Workspace.storeFile().writeAsStringSync(jsonEncode(old));
    final updated = Workspace()..load();
    expect(updated.activePreset, WorkspacePreset.edit);
    updated.applyWorkspacePreset(WorkspacePreset.colour);
    updated.applyWorkspacePreset(WorkspacePreset.edit);
    expect(stacked(updated), isFalse);

    updated.saveWorkspaceAs('Mine');
    updated.resetWorkspaceLayout();
    expect(stacked(updated), isFalse);
    updated.resetWorkspaceLayout();
    expect(stacked(updated), isTrue);
    updated.applyWorkspacePreset(WorkspacePreset.colour);
    updated.applyWorkspacePreset(WorkspacePreset.edit);
    expect(stacked(updated), isTrue);

    for (final panel in panelsIn(groupOf(updated.dock, Panel.align.pane())!)) {
      if (panel != Panel.effectsAndPresets) {
        setPanelVisible(updated.dock, panel, false);
      }
    }
    final trimmed = updated.toJson()..remove('preset');
    Workspace.storeFile().writeAsStringSync(jsonEncode(trimmed));
    expect((Workspace()..load()).activePreset, WorkspacePreset.edit,
        reason: 'closing panels does not make it another preset');
  });

  group('a project\'s arrangement never replaces the user\'s own', () {
    bool stacked(Workspace w) => groupOf(w.dock, Panel.align.pane())!.stacked;
    DockSplit without(Panel panel) {
      final dock = presetLayout(WorkspacePreset.edit);
      setPanelVisible(dock, panel, false);
      return dock;
    }

    void moved(Workspace w) => w
      ..rememberActiveWorkspaceLayout()
      ..keepPresetDock(moved: true)
      ..save();
    Workspace mine(String name) {
      final w = _workspace(name)..applyWorkspacePreset(WorkspacePreset.edit);
      groupOf(w.dock, Panel.align.pane())!.stacked = false;
      moved(w);
      return w;
    }

    test('someone else\'s is borrowed, and the user\'s comes back', () {
      final w = mine('borrowed-dock');
      final own = jsonEncode(w.dock.toJson());
      for (final theirs in [
        presetLayout(WorkspacePreset.edit),
        without(Panel.notes),
      ]) {
        w.borrowDock(theirs, saved: 'edit');
        w.touch();
        moved(w);
        setPanelVisible(w.dock, Panel.align, false);
        moved(w);
        final next = Workspace()..load();
        expect(jsonEncode(next.dock.toJson()), own,
            reason: 'a restart is on the user\'s own');
        w.giveBackDock();
        expect(jsonEncode(w.dock.toJson()), own);
        expect(w.activePreset, WorkspacePreset.edit);
      }

      w.borrowDock(without(Panel.notes), saved: 'edit');
      w.applyWorkspacePreset(WorkspacePreset.edit);
      expect(jsonEncode(w.dock.toJson()), own,
          reason: 'choosing the workspace leaves theirs');
      w.borrowDock(without(Panel.notes));
      w.applyWorkspacePreset(WorkspacePreset.nodes);
      w.applyWorkspacePreset(WorkspacePreset.edit);
      expect(jsonEncode(w.dock.toJson()), own);
    });

    test('an older project of the user\'s own leaves the kept one alone', () {
      final w = mine('older-project-dock');
      for (final older in [
        presetLayout(WorkspacePreset.edit),
        without(Panel.notes),
      ]) {
        w.openDock(older, preset: 'edit');
        w.touch();
        moved(w);
        final next = Workspace()..load();
        for (final now in [next, w]) {
          now.applyWorkspacePreset(WorkspacePreset.edit);
          now.applyWorkspacePreset(WorkspacePreset.nodes);
          now.applyWorkspacePreset(WorkspacePreset.edit);
          expect(stacked(now), isFalse);
          expect(panelVisible(now.dock, Panel.notes), isTrue);
        }
      }
    });

    test('a named workspace is written only by its own changes', () {
      final w = _workspace('named-dock');
      setPanelVisible(w.dock, Panel.align, false);
      w.saveWorkspaceAs('Mine');
      w.save();
      String filed() =>
          jsonEncode(_reopened().userWorkspaces.single.dock);
      final before = filed();

      final next = Workspace()..load();
      expect(next.activeUserWorkspace, 'Mine');
      expect(next.activePreset, isNull);
      next.openDock(without(Panel.notes), preset: 'edit');
      next.touch();
      moved(next);
      expect(filed(), before);
      next.applyUserWorkspace('Mine');
      next.borrowDock(without(Panel.notes), saved: 'edit');
      next.touch();
      moved(next);
      expect(filed(), before);
      next.giveBackDock();
      expect(next.activeUserWorkspace, 'Mine');
      setPanelVisible(next.dock, Panel.notes, false);
      moved(next);
      expect(filed(), isNot(before));
    });

    test('another display\'s arrangement leaves a named workspace alone', () {
      final w = _workspace('display-dock');
      setPanelVisible(w.dock, Panel.align, false);
      w.saveWorkspaceAs('Desk');
      final desk = w.ownSetupDock;
      final before = jsonEncode(w.userWorkspaces.single.dock);

      w.showDock(without(Panel.notes), user: '');
      expect(w.activeUserWorkspace, isNull);
      moved(w);
      expect(jsonEncode(_reopened().userWorkspaces.single.dock), before);

      w.showDock(DockNode.fromJson(bareSetupDock(desk))! as DockSplit,
          user: desk[setupWorkspace]);
      expect((w.activeUserWorkspace, w.activePreset), ('Desk', null));
    });

    test('a workspace renamed under another\'s keeps its own changes', () {
      final w = _workspace('renamed-dock');
      setPanelVisible(w.dock, Panel.align, false);
      w.saveWorkspaceAs('Mine');
      w.borrowDock(without(Panel.notes), saved: 'edit');
      w.renameUserWorkspace('Mine', 'Ours');
      expect((Workspace()..load()).activeUserWorkspace, 'Ours');
      w.giveBackDock();
      expect(w.activeUserWorkspace, 'Ours');
      setPanelVisible(w.dock, Panel.notes, false);
      moved(w);
      expect(jsonEncode(_reopened().userWorkspaces.single.dock),
          jsonEncode(w.dock.toJson()));

      w.borrowDock(without(Panel.align), saved: 'edit');
      w.deleteUserWorkspace('Ours');
      w.saveWorkspaceAs('Ours');
      w.giveBackDock();
      expect(w.activeUserWorkspace, isNull,
          reason: 'the new one holds the other layout');
    });
  });

  test('every display setup knows a workspace by its new name', () {
    final w = _workspace('renamed-setups');
    w.saveWorkspaceAs('Mine');
    w.setupDocks['two'] = w.ownSetupDock;
    w.renameUserWorkspace('Mine', 'Ours');
    expect(w.setupDocks['two']![setupWorkspace], 'Ours');

    w.borrowDock(presetLayout(WorkspacePreset.edit), saved: 'edit');
    w.showOwnDock(presetLayout(WorkspacePreset.colour), user: 'Ours');
    expect(w.ownSetupDock[setupWorkspace], 'Ours');
    expect(w.activeUserWorkspace, isNull);
    w.deleteUserWorkspace('Ours');
    expect(w.setupDocks['two']![setupWorkspace], '');
  });

  group('the file a workspace travels in', () {
    /// Picking the wrong file is a normal thing to do, so it comes back as a
    /// refusal rather than as an exception or a workspace that does nothing.
    test('anything that is not a workspace is refused', () {
      expect(UserWorkspace.fromJson('not json at all'), isNull);
      expect(UserWorkspace.fromJson({'name': 'No tree'}), isNull);
      expect(UserWorkspace.fromJson({'name': 'Bad tree', 'dock': {}}), isNull);
      expect(
          UserWorkspace.fromJson({
            'format': 'lumit-theme',
            'name': 'Wrong sort',
            'dock': defaultLayout().toJson(),
          }),
          isNull,
          reason: 'a theme renamed .lumworkspace is not a workspace');
    });

    test('a long name in Japanese or Cyrillic is kept, and renames', () {
      final long = '編集用の広い画面' * 5;
      final w = _workspace('user-workspace-long')..saveWorkspaceAs(long);
      w.saveWorkspaceAs('Short');
      expect(w.renameUserWorkspace('Short', '$long二'), '$long二');
      expect(_reopened().userWorkspaces.map((s) => s.name), [long, '$long二']);
    });

    test('a corrupt file is skipped rather than fatal', () {
      final w = _workspace('user-workspace-corrupt');
      w.saveWorkspaceAs('Good');
      File('${Workspace.userWorkspaceDir().path}'
              '${Platform.pathSeparator}broken.$workspaceFileExtension')
          .writeAsStringSync('{ not json');

      expect(_reopened().userWorkspaces.map((s) => s.name), ['Good']);
    });
  });
}
