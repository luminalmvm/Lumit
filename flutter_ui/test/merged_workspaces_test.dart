import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:flutter/widgets.dart' show Locale;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/profiles.dart';
import 'package:lumit_flutter/state/workspace.dart';

final _old = jsonDecode(File('test/old_workspaces.json').readAsStringSync())
    as Map<String, dynamic>;

typedef _Json = Map<String, dynamic>;

(Workspace Function(), _Json) _from(String version, String kind,
    {void Function(_Json settings)? also}) {
  final dir = Directory.systemTemp.createTempSync('lumit-merged-workspaces');
  Workspace.storeOverride = '${dir.path}/workspace.json';
  addTearDown(() {
    Workspace.storeOverride = null;
    useLocale(const Locale('en'));
    dir.deleteSync(recursive: true);
  });
  final files = jsonDecode(jsonEncode(_old[version][kind])) as _Json;
  final settings = files['settings'] as _Json;
  also?.call(settings);
  Workspace.storeFile().writeAsStringSync(jsonEncode(settings));
  for (final MapEntry(:key, :value)
      in (files['workspaces'] as _Json).entries) {
    File('${Workspace.userWorkspaceDir().path}/$key')
      ..parent.createSync()
      ..writeAsStringSync(jsonEncode(value));
  }
  return (() => Workspace()..load(), settings);
}

String _places(Object? dock) => Workspace.placedPanels(
    dock is DockSplit ? dock.toJson() : DockNode.fromJson(dock as _Json)!.toJson());

final _compositing = _places(defaultLayout());

List<String> _strip(Workspace w) => [for (final tab in w.workspaceTabs) tab.title];

void _open(Workspace w, _Json session) => w.openDock(
    DockNode.fromJson(session['dock'] as _Json) as DockSplit,
    preset: session['preset'],
    user: session['user_workspace']);

void main() {
  const shipped = ['Compositing', 'Nodes', 'Colour', 'Audio', 'NLE', 'Export'];

  for (final version in _old.keys) {
    test('left as shipped in $version, all three open as Compositing', () {
      final (load, settings) = _from(version, 'untouched');
      for (final w in [load(), load()]) {
        expect(_places(w.dock), _compositing);
        expect(w.activePreset, WorkspacePreset.edit);
        expect(_strip(w), shipped);
        w.applyWorkspacePreset(WorkspacePreset.nodes);
        w.applyWorkspacePreset(WorkspacePreset.edit);
        expect(_places(w.dock), _compositing);
      }
      final w = load();
      for (final project in (settings['sessions'] as _Json).values) {
        w.applyWorkspacePreset(WorkspacePreset.nodes);
        _open(w, project as _Json);
        expect(_places(w.dock), _compositing);
        expect(w.activePreset, WorkspacePreset.edit);
      }
      expect(w.userWorkspaces, isEmpty);
    });
  }

  test('a panel moved after the update stays in Compositing', () {
    final (load, _) = _from('0.12.1', 'untouched', also: (settings) {
      final effects = (settings['sessions'] as _Json)['/work/effects.lum'];
      settings
        ..['dock'] = effects['dock']
        ..['preset'] = 'effects';
    });
    final w = load();
    w.dock.shares[0] = 0.5;
    w.touch();
    final next = load();
    expect(_places(next.dock), _places(w.dock));
    expect(next.activePreset, WorkspacePreset.edit);
    expect(next.userWorkspaces, isEmpty);
  });

  test('Edit as 0.11.2 shipped it, before Properties, opens as Compositing',
      () {
    final (load, _) = _from('0.12.1', 'untouched', also: (settings) {
      final dock = DockNode.fromJson(settings['dock'] as _Json) as DockSplit;
      setPanelVisible(dock, Panel.properties, false);
      settings['dock'] = dock.toJson();
    });
    expect(_places(load().dock), _compositing);
  });

  for (final version in ['0.12.1', 'nightly']) {
    group('Rearranged in $version', () {
      test('the ones they made are kept, by name and by place', () {
        final (load, settings) = _from(version, 'arranged');
        final docks = settings['preset_docks'] as _Json;
        final mine = Workspace.userWorkspaceFile('Mine').readAsStringSync();

        for (final w in [load(), load()]) {
          expect(_places(w.dock), _places(docks['effects']));
          expect((w.activePreset, w.activeUserWorkspace), (null, 'Effects'));
          expect(
              _strip(w),
              version == '0.12.1'
                  ? [
                      ...['Compositing', 'Effects', 'Nodes', 'Colour', 'Audio'],
                      ...['Retiming', 'NLE', 'Export', 'Mine'],
                    ]
                  : [
                      ...['Compositing', 'Nodes', 'Colour', 'Audio'],
                      ...['Retiming', 'NLE', 'Export', 'Mine', 'Effects'],
                    ]);
          expect(w.presetDocks.keys, ['edit']);
        }
        expect(Workspace.userWorkspaceFile('Mine').readAsStringSync(), mine);

        final w = load();
        expect(w.switchToWorkspaceSlot(2), isTrue);
        expect(w.workspaceTabs[1].title, version == '0.12.1' ? 'Effects' : 'Nodes');
        expect(w.isActiveTab(w.workspaceTabs[1]), isTrue);
        w.applyUserWorkspace('Retiming');
        expect(_places(w.dock), _places(docks['retiming']));
        w.applyWorkspacePreset(WorkspacePreset.edit);
        expect(_places(w.dock), _places(docks['edit']));
        expect(_places(w.dock), isNot(_compositing));
        w.resetWorkspaceLayout();
        expect(_places(w.dock), _compositing);
        w.applyUserWorkspace('Effects');
        expect(_places(w.dock), _places(docks['effects']));
      });

      test('a project opens on its own', () {
        final (load, settings) = _from(version, 'arranged');
        final w = load();
        final projects = settings['sessions'] as _Json;
        for (final (path, preset, user) in [
          ('mine', null, 'Mine'),
          ('effects', null, 'Effects'),
          ('retiming', null, 'Retiming'),
          ('edit', WorkspacePreset.edit, null),
          ('effects-before', null, null),
        ]) {
          final project = projects['/work/$path.lum'] as _Json;
          _open(w, project);
          expect(_places(w.dock), _places(project['dock']), reason: path);
          expect((w.activePreset, w.activeUserWorkspace), (preset, user),
              reason: path);
        }
        expect(w.userWorkspaces, hasLength(3));
      });

      test('someone else\'s is only borrowed', () {
        final (_, settings) = _from(version, 'arranged');
        final theirs = (settings['sessions'] as _Json)['/work/effects.lum'];
        final (load, _) = _from(version, 'untouched');
        final w = load();
        w.borrowDock(DockNode.fromJson(theirs['dock'] as _Json) as DockSplit,
            saved: 'effects');
        expect(_places(w.dock), _places(theirs['dock']));
        expect(w.activePreset, WorkspacePreset.edit);
        expect(w.userWorkspaces, isEmpty);
        w.giveBackDock();
        expect(_places(w.dock), _compositing);

        w.borrowDock(
            DockNode.fromJson((settings['preset_docks'] as _Json)['edit']
                as _Json) as DockSplit,
            saved: 'edit');
        w.applyWorkspacePreset(WorkspacePreset.edit);
        expect(_places(w.dock), _compositing);
      });
    });
  }

  DockSplit nightlyExport() => DockSplit(DockAxis.vertical, [
        DockSplit(DockAxis.horizontal, [
          DockPane(Panel.exportSettings),
          DockPane(Panel.viewer),
          DockPane(Panel.exportQueue),
        ], [
          0.30,
          0.48,
          0.22
        ]),
        DockPane(Panel.cutTimeline),
      ], [
        0.68,
        0.32
      ]);
  final export = _places(presetLayout(WorkspacePreset.export));

  test('Export left as nightly shipped it gets the Export timeline', () {
    final (load, _) = _from('nightly', 'untouched', also: (settings) {
      settings
        ..['dock'] = nightlyExport().toJson()
        ..['preset'] = 'export'
        ..['preset_docks'] = {'export': nightlyExport().toJson()};
    });
    for (final w in [load(), load()]) {
      expect(_places(w.dock), export);
      expect(export, contains('exportTimeline'));
      expect(w.activePreset, WorkspacePreset.export);
      w.applyWorkspacePreset(WorkspacePreset.edit);
      w.applyWorkspacePreset(WorkspacePreset.export);
      expect(_places(w.dock), export);
      w.applyWorkspacePreset(WorkspacePreset.edit);
      w.openDock(nightlyExport(), preset: 'export');
      expect(_places(w.dock), export);
      expect(w.activePreset, WorkspacePreset.export);
      expect(w.userWorkspaces, isEmpty);
    }
  });

  test('Export put away behind another workspace gets it too', () {
    final (load, _) = _from('nightly', 'untouched',
        also: (settings) => settings['preset_docks'] = {
              'export': nightlyExport().toJson(),
            });
    final w = load()..applyWorkspacePreset(WorkspacePreset.export);
    expect(_places(w.dock), export);
  });

  test('a rearranged Export stays as it was', () {
    final moved = nightlyExport()..shares[0] = 0.5;
    final (load, _) = _from('nightly', 'untouched', also: (settings) {
      settings
        ..['dock'] = moved.toJson()
        ..['preset'] = 'export'
        ..['preset_docks'] = {'export': moved.toJson()};
    });
    final w = load();
    expect(_places(w.dock), _places(moved));
    w.applyWorkspacePreset(WorkspacePreset.edit);
    w.applyWorkspacePreset(WorkspacePreset.export);
    expect(_places(w.dock), _places(moved));
    w.resetWorkspaceLayout();
    expect(_places(w.dock), export);
  });

  test('a saved workspace already called Effects is left alone', () {
    final (load, settings) = _from('0.12.1', 'arranged');
    final mine = File('${Workspace.userWorkspaceDir().path}/Effects.lumworkspace')
      ..writeAsStringSync(jsonEncode({
        'format': workspaceFileFormat,
        'version': 1,
        'name': 'Effects',
        'dock': presetLayout(WorkspacePreset.colour).toJson(),
      }));
    final was = mine.readAsStringSync();
    final w = load();
    expect(w.activeUserWorkspace, 'Effects 2');
    expect(_places(w.dock),
        _places((settings['preset_docks'] as _Json)['effects']));
    expect(mine.readAsStringSync(), was);
  });

  test('the names are in the person\'s own language', () {
    final (load, _) = _from('0.12.1', 'arranged',
        also: (settings) => settings['interface'] = {'language': 'de'});
    expect(load().activeUserWorkspace, 'Effekte');
  });

  test('one that can\'t be written is tried again', () {
    final (load, settings) = _from('0.12.1', 'arranged');
    final blocked = Directory('${Workspace.userWorkspaceFile('Effects').path}.next')
      ..createSync();
    final w = load();
    final effects = _places((settings['preset_docks'] as _Json)['effects']);
    expect(_places(w.dock), effects);
    expect(w.presetDocks.keys, contains('effects'));
    blocked.deleteSync();
    final next = load()..applyUserWorkspace('Effects');
    expect(_places(next.dock), effects);
  });

  test('the layout for another set of displays is the new one too', () {
    final (load, settings) = _from('0.12.1', 'untouched');
    final w = load();
    w.showDock(DockNode.fromJson(settings['dock'] as _Json) as DockSplit,
        user: '');
    expect(_places(w.dock), _compositing);
    expect(w.activePreset, WorkspacePreset.edit);
  });

  test('a profile put away by an older version is brought up to date', () async {
    final (load, settings) = _from('0.12.1', 'arranged');
    final home = Workspace.storeFile().parent.path;
    File('$home/profiles.json').writeAsStringSync(jsonEncode({
      'current': 'a',
      'profiles': [
        {'id': 'a', 'name': 'Desk'},
        {'id': 'b', 'name': 'Client'},
      ],
    }));
    File('$home/profiles/b.settings.json')
      ..parent.createSync()
      ..writeAsStringSync(jsonEncode({
        'layout': {
          for (final key in ['dock', 'preset', 'user_workspace', 'preset_docks'])
            key: settings[key],
          'workspaces': <String, String>{},
        },
      }));
    Workspace.storeFile().writeAsStringSync('{"version": 2}');
    final w = load();
    final profiles = ProfilesState(w, AccountState(), afterApply: () {});
    await profiles.switchTo(profiles.all.last);
    final docks = settings['preset_docks'] as _Json;
    expect(w.activeUserWorkspace, 'Effects');
    expect(_places(w.dock), _places(docks['effects']));
    expect([for (final u in w.userWorkspaces) u.name], ['Effects', 'Retiming']);
    await profiles.switchTo(profiles.all.first);
    expect(_places(w.dock), _compositing);
    await profiles.switchTo(profiles.all.last);
    expect([for (final u in w.userWorkspaces) u.name], ['Effects', 'Retiming']);
    expect(_places(w.dock), _places(docks['effects']));
  });
}
