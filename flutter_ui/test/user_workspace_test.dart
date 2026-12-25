// The user's own workspaces (docs/07 §1.4, item 7.19): saving the arrangement
// on screen under a name, renaming it, deleting it, sending it to somebody, and
// reaching it from the strip or from `Alt+Shift+1…9`.
//
// The store is a folder of files beside the settings, so every test here writes
// into a scratch folder of its own and reads it back with a second `Workspace` —
// which is the round trip that matters: what a user saves today has to still be
// there after a restart.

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
