import 'dart:io' hide Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/workspace.dart';

void main() {
  setUp(() {
    final dir = Directory.systemTemp.createTempSync('lumit-comp-workspace');
    Workspace.storeOverride = '${dir.path}/workspace.json';
    addTearDown(() {
      Workspace.storeOverride = null;
      dir.deleteSync(recursive: true);
    });
  });

  test('each composition goes back to where it was last edited', () {
    final w = Workspace()..applyWorkspacePreset(WorkspacePreset.colour);
    w.noteCompWorkspace('a');
    w.applyWorkspacePreset(WorkspacePreset.nodes);
    w.noteCompWorkspace('b');
    w.applyWorkspacePreset(WorkspacePreset.export);
    w.noteCompWorkspace('a');
    expect(w.compWorkspace('a', nle: true).preset, WorkspacePreset.colour);
    expect(w.compWorkspace('b', nle: true).preset, WorkspacePreset.nodes);
    expect(w.compWorkspace('c', nle: true).preset, WorkspacePreset.cut);
    expect(w.compWorkspace('c', nle: false).preset, WorkspacePreset.edit);
  });

  test('one of their own is followed when renamed and dropped when deleted',
      () {
    final w = Workspace()..applyWorkspacePreset(WorkspacePreset.colour);
    final mine = w.saveWorkspaceAs('Mine');
    w.noteCompWorkspace('a');
    expect(w.compWorkspace('a', nle: false).user, mine);
    final renamed = w.renameUserWorkspace(mine, 'Ours');
    expect(w.compWorkspace('a', nle: false).user, renamed);
    w.deleteUserWorkspace(renamed!);
    expect(w.compWorkspace('a', nle: false).preset, WorkspacePreset.edit);
    expect(w.compWorkspace('a', nle: true).preset, WorkspacePreset.cut);
  });

  test('the newest are kept, newest first', () {
    final w = Workspace()..applyWorkspacePreset(WorkspacePreset.colour);
    for (var i = 0; i < Workspace.compWorkspacesKept + 5; i++) {
      w.noteCompWorkspace('$i');
    }
    w.noteCompWorkspace('10');
    expect(w.compWorkspaces, hasLength(Workspace.compWorkspacesKept));
    expect(w.compWorkspaces.keys.first, '10');
    expect(w.compWorkspaces.keys, isNot(contains('4')));
    final session = SavedSession(compWorkspaces: w.compWorkspaces);
    final read = SavedSession.fromJson(session.toJson());
    expect(read.compWorkspaces.keys, w.compWorkspaces.keys);
    expect(read, session);
  });
}
