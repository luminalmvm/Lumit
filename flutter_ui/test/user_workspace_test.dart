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
    });

    test('dragging the panels writes back to the workspace in force', () {
      final w = _workspace('user-workspace-drag');
      w.saveWorkspaceAs('Mine');
      setPanelVisible(w.dock, Panel.align, false);
      w.rememberActiveWorkspaceLayout();

      final next = _reopened()..applyUserWorkspace('Mine');
      expect(panelVisible(next.dock, Panel.align), isFalse);
    });
  });

  test('a rearranged preset survives a restart, and is still the one in use',
      () {
    final w = _workspace('preset-restart')
      ..applyWorkspacePreset(WorkspacePreset.edit);
    DockTabs side(Workspace w) => groupOf(w.dock, Panel.text.pane())!;
    side(w)
      ..solo = true
      ..setOpen(Panel.align.pane(), true);
    w.save();

    final stacked = Workspace()..load();
    expect(side(stacked).solo, isTrue);
    expect(side(stacked).open, {Panel.align.pane()});
    expect(stacked.activePreset, WorkspacePreset.edit);

    side(stacked).stacked = false;
    stacked.save();
    final tabs = Workspace()..load();
    expect(side(tabs).stacked, isFalse);
    expect(tabs.activePreset, WorkspacePreset.edit);

    groupOf(tabs.dock, Panel.project.pane())!
      ..stacked = true
      ..solo = true
      ..setOpen(Panel.notes.pane(), true);
    tabs.save();
    final folded = Workspace()..load();
    expect(groupOf(folded.dock, Panel.project.pane())!.open,
        {Panel.notes.pane()});
  });

  test('choosing a preset brings back the user\'s version until it is reset',
      () {
    final w = _workspace('preset-kept')
      ..applyWorkspacePreset(WorkspacePreset.edit);
    bool stacked(Workspace w) => groupOf(w.dock, Panel.text.pane())!.stacked;
    groupOf(w.dock, Panel.text.pane())!.stacked = false;
    w.applyWorkspacePreset(WorkspacePreset.edit);
    expect(stacked(w), isFalse);
    w.applyWorkspacePreset(WorkspacePreset.effects);

    final next = Workspace()..load();
    expect(next.activePreset, WorkspacePreset.effects);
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

    for (final panel in panelsIn(groupOf(updated.dock, Panel.text.pane())!)) {
      if (panel != Panel.effectsAndPresets) {
        setPanelVisible(updated.dock, panel, false);
      }
    }
    final trimmed = updated.toJson()..remove('preset');
    Workspace.storeFile().writeAsStringSync(jsonEncode(trimmed));
    expect((Workspace()..load()).activePreset, WorkspacePreset.edit,
        reason: 'closing panels does not make it another preset');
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
