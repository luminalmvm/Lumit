
import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/easing_curve.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/panels/gradient_ramp.dart';
import 'package:lumit_flutter/state/custom_easings.dart';
import 'package:lumit_flutter/state/saved_gradients.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/profiles.dart';
import 'package:lumit_flutter/state/secret_store.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/custom_theme.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

Workspace _workspace(String name) {
  final dir = Directory('${Directory.systemTemp.path}'
      '${Platform.pathSeparator}lumit-test-$name');
  if (dir.existsSync()) dir.deleteSync(recursive: true);
  Workspace.storeOverride =
      '${dir.path}${Platform.pathSeparator}workspace.json';
  addTearDown(() {
    Workspace.storeOverride = null;
    Workspace.libraryHome = null;
  });
  return Workspace();
}

class _Synced extends AccountState {
  final asked = Completer<void>(), answer = Completer<void>();

  @override
  Future<void> use(String slot, {CloudAccount? remembered}) async {}

  @override
  Future<CloudConfig?> loadConfig() async => null;

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    if (method == 'PUT') return {'rev': 1};
    if (path == '/v1/sync') {
      return {
        'groups': {
          if (!answer.isCompleted) 'appearance': {'rev': 1},
        },
      };
    }
    if (!asked.isCompleted) asked.complete();
    await answer.future;
    return {
      'rev': 1,
      'data': {'color_scheme': 'light'},
    };
  }
}

class _ToServer extends HttpOverrides {
  final int port;
  _ToServer(this.port);

  @override
  HttpClient createHttpClient(SecurityContext? context) =>
      super.createHttpClient(context)
        ..connectionFactory = (_, __, ___) =>
            Socket.startConnect(InternetAddress.loopbackIPv4, port);
}

void main() {
  test('a list that will not read is kept beside the one written over it', () {
    final workspace = _workspace('damaged');
    final settings = File(Workspace.storeOverride!);
    settings.parent.createSync(recursive: true);
    File at(String name) =>
        File('${settings.parent.path}${Platform.pathSeparator}$name');
    const kept = ['workspace.json', 'profiles.json', 'easings.json', 'gradients.json'];
    for (final name in kept) {
      at(name).writeAsStringSync('$name {"ends": here,}');
    }
    workspace
      ..load()
      ..save();
    final profiles =
        ProfilesState(workspace, AccountState(), afterApply: () {});
    addTearDown(profiles.dispose);
    CustomEasings.reload();
    CustomEasings.add('Mine', easingPresets.first.curve);
    SavedGradients.add(GradientRamp.fromText('#fff #000')!);
    for (final name in kept) {
      expect(jsonDecode(at(name).readAsStringSync()), isNotNull);
      expect(at('$name.bad').readAsStringSync(), startsWith(name));
    }
    final told = <String>[];
    onUnread = told.add;
    expect(told.toSet(), {
      l10n.settingsReset,
      l10n.profilesReset,
      l10n.easingsReset,
      l10n.gradientsReset,
    });
  });

  test('a profile comes back as it was left, and the machine stays put',
      () async {
    final w = _workspace('profiles-switch');
    final profiles = ProfilesState(w, AccountState(), afterApply: () {});
    final mine = profiles.current..hadPro = true;
    profiles.rename(mine, 'Mack');
    w.setScheme(LumitColorScheme.darkBlue);
    w.setAutosave(7, 5);
    w.setShareName('Mack');

    final theirs = profiles.add('Client desk');
    await profiles.switchTo(theirs);
    expect(w.colorScheme, LumitColorScheme.darkBlue,
        reason: 'a new profile starts with the settings in force');
    w.setScheme(LumitColorScheme.light);
    w.setAutosave(3, 5);
    w.setAudioDevice('speakers');
    w.interface.uiScale = 1.5;

    await profiles.switchTo(mine);
    expect(w.colorScheme, LumitColorScheme.darkBlue);
    expect(w.autosaveMinutes, 7);
    expect(w.shareName, 'Mack');
    expect(w.audioDevice, 'speakers');
    expect(w.interface.uiScale, 1.5);

    await profiles.switchTo(theirs);
    expect(w.colorScheme, LumitColorScheme.light);
    expect(w.autosaveMinutes, 3);

    final next = ProfilesState(Workspace()..load(), AccountState(),
        afterApply: () {});
    expect(next.all.map((p) => p.name), ['Mack', 'Client desk']);
    expect(next.all.map((p) => p.hadPro), [true, false]);
    expect(next.current.name, 'Client desk');
    expect(next.workspace.colorScheme, LumitColorScheme.light);
  });

  test('settings still arriving stay with the profile they were for', () async {
    final w = _workspace('profiles-late-sync');
    w.setScheme(LumitColorScheme.darkBlue);
    final account = _Synced()
      ..account = const CloudAccount(
          id: 'a', email: 'a@example.com', name: 'A', pro: true);
    final profiles = ProfilesState(w, account, afterApply: () {});
    addTearDown(profiles.dispose);
    final theirs = profiles.add('Client desk');
    await profiles.start();
    await account.asked.future;
    await profiles.switchTo(theirs);
    account.answer.complete();
    await pumpEventQueue();
    expect(w.colorScheme, LumitColorScheme.darkBlue);
  });

  test('a late answer about one sign-in is not taken for another', () async {
    for (final refused in [false, true]) {
      final asked = Completer<void>(), answer = Completer<void>();
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      addTearDown(() => server.close(force: true));
      server.listen((request) async {
        Object said = const <String, dynamic>{};
        if (request.uri.path == '/v1/auth/refresh') {
          final j = jsonDecode(await utf8.decodeStream(request)) as Map;
          final who = j['refresh'] as String;
          if (who == 'mine') {
            asked.complete();
            await answer.future;
            if (refused) request.response.statusCode = 401;
          }
          said = {
            'access': who,
            'access_expires':
                DateTime.now().millisecondsSinceEpoch ~/ 1000 + 900,
          };
        } else if (request.uri.path == '/v1/me') {
          final bearer = request.headers.value('authorization')!;
          said = {'id': bearer.substring('Bearer '.length)};
        }
        request.response.write(jsonEncode(said));
        await request.response.close();
      });
      final secrets = secretStoreOverride = {'a': 'mine', 'b': 'theirs'};
      addTearDown(() => secretStoreOverride = null);
      await HttpOverrides.runWithHttpOverrides(() async {
        final account = AccountState();
        addTearDown(account.dispose);
        final before = account.use('a');
        await asked.future;
        final after = account.use('b');
        await pumpEventQueue();
        answer.complete();
        await Future.wait([before, after]);
        expect(account.account?.id, 'theirs');
      }, _ToServer(server.port));
      expect(secrets, {if (!refused) 'a': 'mine', 'b': 'theirs'});
    }
  });

  test('a sign-in the system will not hand over is left where it is', () async {
    secretStoreOverride = {'a': 'mine'};
    addTearDown(() => secretStoreOverride = null);
    final account = AccountState();
    addTearDown(account.dispose);
    await account.use('a');
    secretStoreOverride = const {};
    expect(await account.accessToken(), isNull);
  });

  test('each profile keeps its own changes to a workspace', () async {
    final w = _workspace('profiles-layouts');
    final profiles = ProfilesState(w, AccountState(), afterApply: () {});
    final mine = profiles.current;
    void change(Panel panel) {
      setPanelVisible(w.dock, panel, false);
      w
        ..rememberActiveWorkspaceLayout()
        ..keepPresetDock(moved: true)
        ..save();
    }

    bool shown(Panel panel) => panelVisible(w.dock, panel);
    w.applyWorkspacePreset(WorkspacePreset.edit);
    change(Panel.align);
    w.saveWorkspaceAs('Mine');
    final theirs = profiles.add('Client desk');
    await profiles.switchTo(theirs);
    expect(w.activeUserWorkspace, 'Mine');
    change(Panel.notes);
    w.applyWorkspacePreset(WorkspacePreset.edit);
    change(Panel.easing);

    await profiles.switchTo(mine);
    expect(w.activeUserWorkspace, 'Mine');
    expect(shown(Panel.notes), isTrue);
    w.applyWorkspacePreset(WorkspacePreset.edit);
    expect((shown(Panel.align), shown(Panel.easing)), (false, true));

    await profiles.switchTo(theirs);
    expect(w.activePreset, WorkspacePreset.edit);
    expect(shown(Panel.easing), isFalse);
    w.applyUserWorkspace('Mine');
    expect(shown(Panel.notes), isFalse);
  });

  test('each profile keeps its own library, and an older one keeps its presets',
      () async {
    final w = _workspace('profiles-library');
    final sep = Platform.pathSeparator;
    final settings = File(Workspace.storeOverride!).parent.path;
    void write(String path, Object json) => File('$settings$sep$path')
      ..parent.createSync(recursive: true)
      ..writeAsStringSync(jsonEncode(json));
    // Two profiles from before each had a library of its own. The second
    // kept its top-level presets and its themes in its settings.
    write('profiles.json', {
      'current': 'a',
      'profiles': [
        {'id': 'a', 'name': 'Mack'},
        {'id': 'b', 'name': 'Client'},
      ],
    });
    write('profiles${sep}b.settings.json', {
      'presets': {
        'files': {'Glow.lumfx': 'glow'},
      },
      'appearance': {
        'custom_themes': [
          CustomTheme.from('Dusk', LumitTheme.light()).toJson(),
        ],
        'custom_theme': 'Dusk',
      },
    });
    final profiles = ProfilesState(w, AccountState(), afterApply: () {});
    final mine = profiles.current;
    final older = profiles.all.last;
    expect(profiles.homeOf(mine), isNull,
        reason: 'the profile in use keeps the folders it has');
    w.saveCustomTheme(CustomTheme.from('Night', LumitTheme.dark()));
    List<String> themes() => [for (final t in w.customThemes) t.name];

    await profiles.switchTo(older);
    expect(
        File('${profiles.homeOf(older)}${sep}presets${sep}Glow.lumfx')
            .readAsStringSync(),
        'glow');
    expect(themes(), ['Dusk']);
    expect(w.customThemeName, 'Dusk');

    final added = profiles.add('Desk');
    await profiles.switchTo(added);
    expect(themes(), ['Dusk']);
    w.saveCustomTheme(CustomTheme.from('Noon', LumitTheme.light()));
    expect(themes(), ['Dusk', 'Noon']);

    await profiles.switchTo(older);
    expect(themes(), ['Dusk']);
    await profiles.switchTo(mine);
    expect(themes(), ['Night']);

    final home = profiles.homeOf(added)!;
    await profiles.remove(added);
    expect(Directory(home).existsSync(), isFalse);
  });

  test('a gradient kept on each of two machines stands on both', () {
    _workspace('gradient-merge');
    SavedGradients.reload();
    GradientRamp ramp(String text) => GradientRamp.fromText(text)!;
    final file = SavedGradients.storeFile();
    SavedGradients.add(ramp('#f00 #00f'));
    final base = file.readAsStringSync();
    SavedGradients.add(ramp('#0f0 #00f'));
    final here = file.readAsStringSync();
    file.writeAsStringSync(base);
    SavedGradients.add(ramp('#fff #000'));
    final merged = mergeSettings({'gradients': base}, {'gradients': here},
        {'gradients': file.readAsStringSync()}) as Map<String, dynamic>;
    file.writeAsStringSync(merged['gradients'] as String);
    SavedGradients.reload();
    expect(SavedGradients.all, hasLength(3));
  });

  test('a profile with nothing kept takes nothing from the last one',
      () async {
    final w = _workspace('library-empty');
    SavedGradients.reload();
    CustomEasings.reload();
    final profiles = ProfilesState(w, AccountState(), afterApply: () {});
    addTearDown(profiles.dispose);
    final mine = profiles.current..hadPro = true;
    final theirs = profiles.add('Client desk');
    await profiles.switchTo(theirs);
    SavedGradients.add(GradientRamp.fromText('#f00 #00f')!);
    CustomEasings.add('Theirs', easingPresets.first.curve);
    await profiles.switchTo(mine);
    expect(SavedGradients.all, isEmpty);
    expect(CustomEasings.all, isEmpty);
    await profiles.switchTo(theirs);
    expect(SavedGradients.all, hasLength(1));
    expect(CustomEasings.all, hasLength(1));
  });

  test('edits on two machines merge setting by setting', () {
    const base = {
      'theme': 'dark',
      'interface': {'compact': false, 'tooltips': true},
      'old': 1,
    };
    final here = {
      'theme': 'light',
      'interface': {'compact': false, 'tooltips': false},
      'old': 1,
    };
    final there = {
      'theme': 'blue',
      'interface': {'compact': true, 'tooltips': true},
      'new': 2,
    };
    expect(mergeSettings(base, here, there), {
      // Changed on both: this machine's is kept.
      'theme': 'light',
      'interface': {'compact': true, 'tooltips': false},
      'new': 2,
    });

    // Saved easings travel as the text of their file. One added on each
    // machine, one changed here and removed there: all three stand.
    String easings(List<Object> list) =>
        const JsonEncoder.withIndent('  ').convert(list);
    final merged = mergeSettings(
      {'easings': easings([{'name': 'Snap', 'v': 1}])},
      {'easings': easings([{'name': 'Snap', 'v': 2}, {'name': 'Mine'}])},
      {'easings': easings([{'name': 'Theirs'}])},
    ) as Map<String, dynamic>;
    expect(jsonDecode(merged['easings'] as String), [
      {'name': 'Snap', 'v': 2},
      {'name': 'Mine'},
      {'name': 'Theirs'},
    ]);
  });
}
