import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/workspace.dart';

const _untouched = {
  'navigator': true,
  'navigator_width': 178,
  'shown': 'project',
  'project': {
    'size': 54.0,
    'strips': false,
    'info': false,
    'sort': 'manual',
    'down': false,
    'selection_strip': true,
    'selection_by_type': true,
    'closed': ['a folder'],
  },
  'library': {
    'size': 54.0,
    'strips': false,
    'info': false,
    'sort': 'name',
    'down': false,
    'selection_strip': true,
    'selection_by_type': true,
    'closed': <String>[],
    'folder': 'loops',
  },
};

Map<String, Object?> _changed({
  Object navigator = true,
  Map<String, Object?> project = const {},
  Map<String, Object?> library = const {},
}) =>
    {
      ..._untouched,
      'navigator': navigator,
      'project': {..._untouched['project']! as Map, ...project},
      'library': {..._untouched['library']! as Map, ...library},
    };

void main() {
  setUp(() {
    final home = Directory.systemTemp.createTempSync('lumit-asset-look');
    Workspace.storeOverride = '${home.path}/workspace.json';
    addTearDown(() {
      Workspace.storeOverride = null;
      home.deleteSync(recursive: true);
    });
  });

  Workspace opened([Map<String, Object?>? saved]) {
    if (saved != null) {
      Workspace.storeFile()
          .writeAsStringSync(jsonEncode({'version': 2, 'asset_browser': saved}));
    }
    return Workspace()..load();
  }

  num size(Workspace w, [String of = 'project']) =>
      (w.assetLook[of]! as Map)['size'] as num;
  bool sidebar(Workspace w) => w.assetLook['navigator'] as bool;
  void choose(Workspace w, num size) {
    w.assetLook['project'] = {...w.assetLook['project']! as Map, 'size': size};
    w.save();
  }

  Map<WorkspacePreset, (num, num, bool)> looks(Workspace w) => {
        for (final preset in WorkspacePreset.values)
          preset: () {
            w.applyWorkspacePreset(preset);
            return (size(w), size(w, 'library'), sidebar(w));
          }(),
      };

  test('settings nobody changed take the new look, and stay for older versions',
      () {
    for (final saved in [null, _untouched]) {
      final w = opened(saved);
      expect(looks(w), {
        for (final preset in WorkspacePreset.values)
          preset: preset == WorkspacePreset.cut ? (41, 41, true) : (0, 0, false),
      });
      w.save();
      if (saved == null) continue;
      final file = jsonDecode(Workspace.storeFile().readAsStringSync()) as Map;
      expect({...file['asset_browser'] as Map}..remove('workspaces'), saved);
    }
  });

  test('what was changed before is kept in every workspace', () {
    for (final (navigator, project, library, want) in [
      (true, {'size': 80.0}, {'size': 12.0}, (80, 12, null)),
      (false, {'size': 0.0}, {'size': 0.0}, (0, 0, false)),
      (true, {'strips': true}, {'size': 54.0}, (54, null, null)),
    ]) {
      final saved =
          _changed(navigator: navigator, project: project, library: library);
      final w = opened(saved);
      for (final preset in WorkspacePreset.values) {
        w.applyWorkspacePreset(preset);
        final nle = preset == WorkspacePreset.cut;
        expect((size(w), size(w, 'library'), sidebar(w)),
            (want.$1, want.$2 ?? (nle ? 41 : 0), want.$3 ?? nle),
            reason: '$preset with $project');
      }
      w.saveWorkspaceAs('Mine');
      expect(size(w), want.$1);
    }
    final sorted = opened(_changed(
        project: {'sort': 'date', 'down': true, 'selection_strip': false}));
    expect(
        sorted.assetLook['project'],
        allOf(containsPair('size', 0), containsPair('sort', 'date'),
            containsPair('down', true), containsPair('selection_strip', false)));
  });

  test('a choice outlasts every switch and a restart', () {
    var w = opened(_untouched);
    final chosen = <WorkspacePreset, num>{};
    for (final (i, preset) in WorkspacePreset.values.indexed) {
      w.applyWorkspacePreset(preset);
      choose(w, chosen[preset] = 60 + i);
    }
    for (final again in [false, true]) {
      if (again) w = opened();
      for (final preset in [...WorkspacePreset.values, ...WorkspacePreset.values.reversed]) {
        w.applyWorkspacePreset(preset);
        expect(size(w), chosen[preset], reason: '$preset, restarted $again');
      }
    }
  });

  test('a new workspace starts as the one on screen and goes its own way', () {
    final w = opened()..applyWorkspacePreset(WorkspacePreset.audio);
    choose(w, 70);
    w.saveWorkspaceAs('Mine');
    expect(size(w), 70);
    choose(w, 5);
    w.applyWorkspacePreset(WorkspacePreset.audio);
    expect(size(w), 70);
    w.applyUserWorkspace('Mine');
    expect(size(w), 5);

    expect(w.renameUserWorkspace('Mine', 'Ours'), 'Ours');
    expect(size(w), 5);
    final next = opened()..applyUserWorkspace('Ours');
    expect(size(next), 5);

    next.deleteUserWorkspace('Ours');
    expect(size(next), 5);
    next.applyWorkspacePreset(WorkspacePreset.audio);
    expect(size(next), 70);
    next.saveWorkspaceAs('Ours');
    expect(size(next), 70);
  });

  test('deleting a workspace that is not open leaves the open one alone', () {
    final w = opened()..saveWorkspaceAs('Mine');
    choose(w, 90);
    w.applyWorkspacePreset(WorkspacePreset.edit);
    choose(w, 33);
    w.deleteUserWorkspace('Mine');
    expect(size(w), 33);
    w.saveWorkspaceAs('Mine');
    expect(size(w), 33);
  });

  test('Reset workspace puts back one look and no other', () {
    final w = opened(_changed(navigator: false, project: {'size': 80.0}));
    for (final preset in [WorkspacePreset.edit, WorkspacePreset.cut]) {
      w.applyWorkspacePreset(preset);
      choose(w, 65);
    }
    w.resetWorkspaceLayout();
    expect((size(w), sidebar(w)), (41, true));
    w.applyWorkspacePreset(WorkspacePreset.edit);
    expect(size(w), 65);
    w.resetWorkspaceLayout(WorkspacePreset.edit);
    expect((size(w), sidebar(w)), (0, false));
    w.saveWorkspaceAs('Mine');
    choose(w, 50);
    w.resetWorkspaceLayout();
    expect(w.activePreset, WorkspacePreset.edit);
    w.applyUserWorkspace('Mine');
    expect(size(w), 50);
  });

  test('an imported workspace opens to suit its panels', () {
    final w = opened(_changed(project: {'size': 80.0}));
    for (final (preset, want) in [
      (WorkspacePreset.cut, (41, true)),
      (WorkspacePreset.colour, (0, false)),
    ]) {
      final name = w.importUserWorkspace(
          UserWorkspace('Theirs', presetLayout(preset).toJson()));
      final file = jsonDecode(Workspace.storeFile().readAsStringSync()) as Map;
      expect((file['asset_browser'] as Map)['workspaces'],
          contains(WorkspaceTab.user(name).id));
      w.applyUserWorkspace(name);
      expect((size(w), sidebar(w)), want);
      choose(w, 25);
      w.applyWorkspacePreset(WorkspacePreset.edit);
      w.applyUserWorkspace(name);
      expect(size(w), 25);
    }
  });

  DockSplit rearranged(WorkspacePreset preset, double by) {
    final dock = presetLayout(preset);
    dock.shares[0] += by;
    return dock;
  }

  test('a project opened as it was left keeps the look it had', () {
    final w = opened()..dock = rearranged(WorkspacePreset.edit, .1);
    w.saveWorkspaceAs('Mine');
    choose(w, 80);
    final left = rearranged(WorkspacePreset.edit, .1);
    w.dock = rearranged(WorkspacePreset.edit, .2);
    w
      ..touch()
      ..openDock(left, preset: '', user: 'Mine');
    expect((w.activePreset, w.activeUserWorkspace, size(w)), (null, null, 80));
    choose(w, 30);
    expect(size(w), 30);
    w.applyUserWorkspace('Mine');
    expect(size(w), 80);
    w.renameUserWorkspace('Mine', 'Ours');
    w.openDock(left, preset: '', user: 'Mine');
    expect((w.activeUserWorkspace, size(w)), (null, 80));
  });

  test('deleting a workspace leaves the look of a borrowed arrangement', () {
    final w = opened()..dock = rearranged(WorkspacePreset.edit, .1);
    w.saveWorkspaceAs('Mine');
    choose(w, 80);
    w.borrowDock(rearranged(WorkspacePreset.edit, .3), saved: '');
    expect((w.activePreset, w.activeUserWorkspace, size(w)), (null, null, 80));
    choose(w, 30);
    w.deleteUserWorkspace('Mine');
    expect(size(w), 30);
  });

  test('two windows keep what each one chose', () {
    Workspace.storeFile().writeAsStringSync(jsonEncode({
      'version': 2,
      'asset_browser': _untouched,
      'preset_docks': {
        'colour': rearranged(WorkspacePreset.colour, .1).toJson()
      },
    }));
    final (one, two) = (opened(), opened());
    two.applyWorkspacePreset(WorkspacePreset.colour);
    choose(two, 62);
    one
      ..applyWorkspacePreset(WorkspacePreset.colour)
      ..applyWorkspacePreset(WorkspacePreset.edit);
    choose(one, 61);
    final next = opened()..applyWorkspacePreset(WorkspacePreset.edit);
    expect(size(next), 61);
    next.applyWorkspacePreset(WorkspacePreset.colour);
    expect(size(next), 62);
  });
}
