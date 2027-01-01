// Profiles: one person's way of working, kept apart from another's.
//
// A profile is a name and a set of settings: how Lumit looks, its shortcuts,
// its panel layout, its preferences, and the easings and expressions a person
// has saved. It also has a library of its own (presets, styles, themes and
// the rest), kept in its own folder. Several can live on one machine, and
// switching puts one away and takes another out. None of that needs an
// account.
//
// A profile signed in to an account with Lumit Pro is also kept on Lumit's
// server, so signing in on another machine brings it along, and a change on
// one shows up on the others.
//
// What a profile never holds is anything about the machine: where the cache
// is and how big, which audio device plays, recent projects and where their
// windows were. Those stay put whoever is using it.
//
// Settings are handled a group at a time ([ProfileGroup]). A group is plain
// JSON, read out of the live settings and written back into them, which is
// all switching and syncing either need.

import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/library.dart'
    show libraryFolders, libraryUseHome;
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../theme/custom_theme.dart';
import '../theme/theme_file.dart';

import 'account.dart';
import 'custom_easings.dart';
import 'saved_gradients.dart';
import 'secret_store.dart';
import 'workspace.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// The groups a profile's settings fall into. Each can be left out of sync on
/// its own, and the names are what the server files them under.
enum ProfileGroup {
  appearance,
  shortcuts,
  layout,
  preferences,
  library;

  List<String> get keys => switch (this) {
        appearance => const [
            'color_scheme',
            'theme_shape',
            'custom_style',
            'accent_override',
            'animation_level',
            'custom_theme',
            'themed_scopes',
            'themed_effect_graphs',
            'themed_viewer_surround',
            'curve_plot_size',
            'smooth_zoomed_viewer',
          ],
        shortcuts => const ['keymap', 'keymap_set'],
        layout => const ['dock', 'preset', 'user_workspace', 'preset_docks'],
        preferences => const [
            'interface',
            'show_welcome_on_launch',
            'auto_update',
            'autosave_minutes',
            'autosave_keep',
            'precompose_move_attributes',
            'precompose_adjust_duration',
            'precompose_open_new_comp',
            'last_comp_settings',
            'added_codecs',
            'start_in_cut',
            'timeline_columns',
            'default_expression_language',
            'share_name',
            'share_router',
            'share_relay',
            'share_cloud',
            'share_give',
            'share_take',
          ],
        library => const [
            'favourite_effects',
            'title_template',
            'saved_expressions',
            'saved_expression_languages',
            'recent_colours',
            'palette_recents',
          ],
      };
}

/// The interface scale belongs to the screen it was chosen on, so it is the
/// one preference that stays behind.
const _scaleKeys = ['ui_scale', 'ui_scale_user'];

/// The most a group may come to before it is left out of a sync. The server
/// takes a mebibyte, and this leaves room for the envelope.
const int _groupLimit = 900 * 1024;

class Profile {
  final String id;
  String name;

  /// An index into the theme's people colours, for the disc its initial
  /// sits on.
  int colour;

  /// The account it was last signed in to, to show before the server has
  /// been asked again.
  CloudAccount? account;

  bool hadPro;

  /// Whether it syncs at all, and the groups that are left out when it does.
  bool sync;
  final Set<ProfileGroup> unsynced;

  /// The folder its library lives in, or null for the folders Lumit kept
  /// the library in before profiles had their own. That is the profile that
  /// was in use when this build first ran, so nothing of it moves.
  String? libraryHome;

  Profile({
    required this.id,
    required this.name,
    this.colour = 1,
    this.account,
    this.hadPro = false,
    this.sync = true,
    Set<ProfileGroup>? unsynced,
    this.libraryHome,
  }) : unsynced = unsynced ?? {};

  String get slot => 'sign-in/$id';

  Map<String, dynamic> toJson() => {
        'id': id,
        'name': name,
        'colour': colour,
        if (account != null) 'account': account!.toJson(),
        if (hadPro) 'had_pro': true,
        'sync': sync,
        'unsynced': [for (final g in unsynced) g.name],
        if (libraryHome != null) 'library_home': libraryHome,
      };

  static Profile? from(Object? j) {
    if (j is! Map || j['id'] is! String || j['name'] is! String) return null;
    final who = j['account'];
    final groups = ProfileGroup.values.asNameMap();
    return Profile(
      id: j['id'] as String,
      name: j['name'] as String,
      colour: j['colour'] is int ? j['colour'] as int : 1,
      account:
          who is Map<String, dynamic> ? CloudAccount.from(who) : null,
      hadPro: j['had_pro'] == true,
      sync: j['sync'] != false,
      unsynced: {
        if (j['unsynced'] case final List<dynamic> off)
          for (final name in off)
            if (groups[name] case final group?) group,
      },
      libraryHome:
          j['library_home'] is String ? j['library_home'] as String : null,
    );
  }
}

enum SyncStatus { off, idle, syncing, failed }

/// Three-way merge of two edits to the same JSON. Where both sides are maps
/// it goes key by key, so a change to one setting here and another there
/// both stand. Where only one side changed a value that side's is kept, and
/// where both did, this machine's is: the person is looking at it.
@visibleForTesting
Object? mergeSettings(Object? base, Object? local, Object? remote) {
  if (local is Map && remote is Map) {
    final was = base is Map ? base : const <dynamic, dynamic>{};
    final merged = <String, dynamic>{};
    for (final key in {...local.keys, ...remote.keys}) {
      final value = mergeSettings(was[key], local[key], remote[key]);
      final gone = !local.containsKey(key) || !remote.containsKey(key);
      // A key one side removed stays removed, unless the other changed it.
      if (value == null && gone) continue;
      merged['$key'] = value;
    }
    return merged;
  }
  return _mergeNamed(base, local, remote) ??
      (_same(local, base) ? remote : local);
}

/// Lists of named entries, such as the saved easings (kept as the text of
/// their file), merged an entry at a time, so an easing added here and
/// another added there both stand. An entry changed on one side takes that
/// side, changed on both takes this machine's, and one removed on one side
/// goes unless the other changed it. This machine's order is kept, with the
/// other's new entries after. Null when the values are not such lists.
Object? _mergeNamed(Object? base, Object? local, Object? remote) {
  if ((local is String) != (remote is String)) return null;
  List<Map<dynamic, dynamic>>? entries(Object? value) {
    var list = value;
    if (value is String) {
      try {
        list = jsonDecode(value);
      } catch (_) {
        return null;
      }
    }
    if (list is! List || list.any((e) => e is! Map || e['name'] is! String)) {
      return null;
    }
    return list.cast<Map<dynamic, dynamic>>();
  }

  final here = entries(local), there = entries(remote);
  if (here == null || there == null) return null;
  Map<Object?, Map<dynamic, dynamic>> named(List<Map<dynamic, dynamic>> l) =>
      {for (final e in l) e['name']: e};
  final was = named(entries(base) ?? const []);
  final mine = named(here), theirs = named(there);
  final merged = <Map<dynamic, dynamic>>[];
  for (final name in {...mine.keys, ...theirs.keys}) {
    final (l, r, b) = (mine[name], theirs[name], was[name]);
    final entry = l == null
        ? (_same(r, b) ? null : r)
        : r == null
            ? (_same(l, b) ? null : l)
            : (_same(l, b) ? r : l);
    if (entry != null) merged.add(entry);
  }
  return local is String
      ? const JsonEncoder.withIndent('  ').convert(merged)
      : merged;
}

bool _same(Object? a, Object? b) => jsonEncode(a) == jsonEncode(b);

/// Whether a file name from a profile's settings stays in its folder. These
/// names may have come from the server.
bool _safeName(String name) =>
    !name.contains('/') && !name.contains(r'\') && !name.startsWith('.');

/// Copy each `[from, to]`: a folder with all it holds, or one file. Hidden
/// names stay behind, the library sync's own folder among them.
void _copyAll(List<List<String>> pairs) {
  for (final [from, to] in pairs) {
    _copy(from, to);
  }
}

void _copy(String from, String to) {
  try {
    if (FileSystemEntity.isFileSync(from)) {
      Directory(to).parent.createSync(recursive: true);
      File(from).copySync(to);
    } else if (FileSystemEntity.isDirectorySync(from)) {
      Directory(to).createSync(recursive: true);
      for (final entry in Directory(from).listSync()) {
        final name = entry.path.split(RegExp(r'[\\/]')).last;
        if (name.startsWith('.')) continue;
        _copy(entry.path, '$to${Platform.pathSeparator}$name');
      }
    }
  } catch (_) {
    // What could be copied was.
  }
}

class ProfilesState extends ChangeNotifier {
  final Workspace workspace;
  final AccountState account;

  /// Called once settings have been written into [workspace] from a profile
  /// or from the server, for whoever has to hand them on: the keymap to the
  /// engine, the autosave interval, the limits on sharing.
  final VoidCallback afterApply;

  ProfilesState(this.workspace, this.account, {required this.afterApply}) {
    _load();
  }

  final List<Profile> all = [];
  late Profile current;

  bool get proLapsed => current.hadPro && !account.pro;

  /// Called before a switch puts the library away, and after it has taken
  /// the next one out, for whoever keeps the library in step.
  Future<void> Function()? beforeSwitch;
  VoidCallback? afterSwitch;

  /// A new profile's library while it is still being copied, by profile.
  final Map<String, Future<void>> _copies = {};

  SyncStatus status = SyncStatus.off;
  DateTime? lastSynced;

  Timer? _settle, _beat;
  bool _started = false, _applying = false, _busy = false, _again = false;
  bool _gone = false;
  String? _wasSignedInTo;

  static const JsonEncoder _pretty = JsonEncoder.withIndent('  ');

  Directory get _dir => Workspace.storeFile().parent;
  File get _index => File('${_dir.path}${Platform.pathSeparator}profiles.json');
  File _file(String id, String what) => File('${_dir.path}'
      '${Platform.pathSeparator}profiles${Platform.pathSeparator}$id.$what.json');

  void _load() {
    Object? inUse;
    var homed = false;
    try {
      final j = jsonDecode(_index.readAsStringSync());
      if (j is Map) {
        inUse = j['current'];
        homed = j['homes'] == true;
        for (final entry in j['profiles'] as List<dynamic>? ?? const []) {
          final profile = Profile.from(entry);
          if (profile != null) all.add(profile);
        }
      }
    } catch (_) {
      setAside(_index, () => l10n.profilesReset);
    }
    if (all.isEmpty) {
      // The settings this machine already has become the first profile,
      // named as the person is named to others in a shared project.
      all.add(Profile(
          id: const Uuid().v4(), name: workspace.shareName?.trim() ?? ''));
    }
    current = all.firstWhere((p) => p.id == inUse, orElse: () => all.first);
    // Profiles from before each had a library of its own: the one in use
    // keeps the folders it has, and every other one gets a home, filled the
    // first time it is taken out.
    if (!homed) {
      for (final p in all) {
        if (p != current) p.libraryHome ??= _homeFor(p.id);
      }
      _save();
    }
    // The workspace read its folders as it loaded, from the same list, so
    // they are read again only if that has since changed.
    final read = Workspace.libraryHome;
    _useHome();
    if (Workspace.libraryHome != read) {
      workspace.reloadThemes();
      workspace.reloadStyles();
    }
  }

  String _homeFor(String id) => '${_dir.path}${Platform.pathSeparator}profiles'
      '${Platform.pathSeparator}$id${Platform.pathSeparator}library';

  /// The folder [profile]'s library lives in, or null for the folders Lumit
  /// has always used.
  String? homeOf(Profile profile) => profile.libraryHome;

  void _useHome() {
    final home = homeOf(current);
    Workspace.libraryHome = home;
    try {
      libraryUseHome(home: home);
    } catch (_) {
      // No engine to tell, as in a test.
    }
  }

  /// Copy the library in use into [home], away from the interface.
  Future<void> _copyLibrary(String home) async {
    final sep = Platform.pathSeparator;
    final pairs = [
      [Workspace.stylesFolder(), '$home${sep}styles'],
      [Workspace.themesFolder(), '$home${sep}themes'],
      [Workspace.shortcutsFolder(), '$home${sep}shortcuts'],
    ];
    try {
      final engine = libraryFolders();
      pairs.addAll([
        [engine.presets, '$home${sep}presets'],
        [engine.lenses, '$home${sep}lenses'],
        [engine.flares, '$home${sep}flares'],
        [engine.fonts, '$home${sep}fonts'],
        [engine.luts, '$home${sep}luts'],
        [engine.templates, '$home${sep}templates'],
        [engine.exportPresets, '$home${sep}export-presets.json'],
      ]);
    } catch (_) {
      // No engine, as in a test: the interface's own folders only.
    }
    await compute(_copyAll, pairs);
  }

  /// Fill the home of a profile from before each had its own, the first
  /// time it is taken out. Back then the library was shared, apart from the
  /// presets at the top of the folder and the themes, which its settings
  /// kept. So it gets the library in use with those put back, and nothing
  /// it had is lost.
  Future<void> _seed(Profile profile, Map<String, dynamic>? kept) async {
    final home = homeOf(profile);
    if (home == null || Directory(home).existsSync()) return;
    await _copyLibrary(home);
    final sep = Platform.pathSeparator;
    if (kept?['presets'] case {'files': final Map<dynamic, dynamic> files}) {
      final dir = Directory('$home${sep}presets');
      try {
        for (final file in dir.listSync().whereType<File>()) {
          file.deleteSync();
        }
      } catch (_) {
      }
      for (final MapEntry(:key, :value) in files.entries) {
        if (key is! String || value is! String || !_safeName(key)) continue;
        _writeText(File('${dir.path}$sep$key'), value);
      }
    }
    if (kept?['appearance']
        case {'custom_themes': final List<dynamic> themes}) {
      final dir = '$home${sep}themes';
      try {
        Directory(dir).deleteSync(recursive: true);
      } catch (_) {
      }
      for (final entry in themes) {
        if (entry is! Map) continue;
        final theme = CustomTheme.fromJson(entry.cast<String, dynamic>());
        if (theme != null) writeThemeFileInto(dir, theme);
      }
    }
  }

  void _save() {
    try {
      _index.parent.createSync(recursive: true);
      writeWhole(
          _index,
          _pretty.convert({
            'homes': true,
            'current': current.id,
            'profiles': [for (final p in all) p.toJson()],
          }));
    } catch (_) {
      // A disk that will not take it loses the list, not the settings.
    }
  }

  /// Begin talking to the server: pick up the current profile's sign-in,
  /// and keep it in step from then on. Not called by a test, which is what
  /// keeps a test run off the network.
  Future<void> start() async {
    if (_started) return;
    _started = true;
    account.addListener(_accountChanged);
    workspace.addListener(_settingsChanged);
    // Changes made elsewhere are looked for now and then. Ones made here
    // go as they are made.
    _beat = Timer.periodic(const Duration(minutes: 2), (_) => syncNow());
    unawaited(account.loadConfig());
    await account.use(current.slot, remembered: current.account);
    unawaited(syncNow());
  }

  void _accountChanged() {
    final now = account.account;
    current.account = now;
    if (now != null && (now.pro || now.subscription != null)) {
      current.hadPro = true;
    }
    // A profile nobody named takes the name its account goes by.
    if (now != null && current.name.trim().isEmpty) current.name = now.name;
    _save();
    if (now?.id != _wasSignedInTo) {
      _wasSignedInTo = now?.id;
      if (now != null) unawaited(syncNow());
    }
    _noteStatus();
    notifyListeners();
  }

  Profile add(String name) {
    final taken = {for (final p in all) p.colour};
    var colour = 1;
    while (taken.contains(colour) && colour < 8) {
      colour++;
    }
    final id = const Uuid().v4();
    final made = Profile(
        id: id,
        name: name.trim(),
        colour: colour,
        sync: true,
        libraryHome: _homeFor(id));
    all.add(made);
    _write(_file(made.id, 'settings'), _export());
    // A switch to it waits for this.
    _copies[id] = _copyLibrary(_homeFor(id)).whenComplete(() {
      _copies.remove(id);
    });
    _save();
    notifyListeners();
    return made;
  }

  void rename(Profile profile, String name) {
    profile.name = name.trim();
    _save();
    notifyListeners();
  }

  /// Take a profile off this machine. The one in use stays. An account it
  /// was signed in to is not touched, only forgotten here.
  Future<void> remove(Profile profile) async {
    if (profile == current || !all.remove(profile)) return;
    await deleteSecret(profile.slot);
    for (final what in [
      for (final group in ProfileGroup.values) 'before-sync.${group.name}',
      'settings',
      'synced',
      'reviews',
      'backup',
      'library',
      'library-index',
      'library-listing',
    ]) {
      try {
        _file(profile.id, what).deleteSync();
      } catch (_) {
      }
    }
    // Its library too, but only where Lumit put it: a hand-edited list must
    // never point this at anything else.
    await _copies[profile.id];
    try {
      // The library sync's own folder for it: incoming, trash, conflicts.
      Directory('${_dir.path}${Platform.pathSeparator}profiles'
              '${Platform.pathSeparator}${profile.id}.library')
          .deleteSync(recursive: true);
    } catch (_) {
    }
    final home = homeOf(profile);
    if (home != null && home == _homeFor(profile.id)) {
      try {
        Directory(home).deleteSync(recursive: true);
        Directory(home).parent.deleteSync();
      } catch (_) {
        // Never made, or something else is in there.
      }
    }
    _save();
    notifyListeners();
  }

  Future<void> switchTo(Profile next) async {
    // One switch at a time: a second waits for the first to land.
    for (var under = _switching; under != null; under = _switching) {
      await under;
    }
    if (next == current || !all.contains(next)) return;
    final done = Completer<void>();
    _switching = done.future;
    try {
      await beforeSwitch?.call();
      try {
        _write(_file(current.id, 'settings'), _export());
        final kept = _read(_file(next.id, 'settings'));
        await _copies[next.id];
        await _seed(next, kept);
        current = next;
        _save();
        _useHome();
        if (kept != null) {
          // Reads the themes and styles from the new home as it goes.
          _apply(kept, ProfileGroup.values, whole: true);
        } else {
          workspace.reloadThemes();
          workspace.reloadStyles();
        }
        status = SyncStatus.off;
        lastSynced = null;
        notifyListeners();
        if (_started) await account.use(next.slot, remembered: next.account);
      } finally {
        // Whatever failed above, the library is never left paused.
        afterSwitch?.call();
      }
      if (_started) unawaited(syncNow());
    } finally {
      _switching = null;
      done.complete();
    }
  }

  Future<void>? _switching;

  Map<String, dynamic> _export() =>
      {for (final group in ProfileGroup.values) group.name: _read1(group)};

  Map<String, dynamic> _read1(ProfileGroup group) {
    final live = workspace.toJson();
    final data = <String, dynamic>{
      for (final key in group.keys)
        if (live.containsKey(key)) key: live[key],
    };
    switch (group) {
      case ProfileGroup.preferences:
        if (data['interface'] case final Map<String, dynamic> interface) {
          data['interface'] = {
            for (final MapEntry(:key, :value) in interface.entries)
              if (!_scaleKeys.contains(key)) key: value,
          };
        }
      case ProfileGroup.layout:
        data['workspaces'] = _files(Workspace.userWorkspaceDir());
      case ProfileGroup.library:
        data['easings'] = _text(CustomEasings.storeFile());
        if (_text(SavedGradients.storeFile()) case final gradients?) {
          data['gradients'] = gradients;
        }
      default:
    }
    // Through text and back, so what is compared and kept is exactly what a
    // file or the server would hand back.
    return jsonDecode(jsonEncode(data)) as Map<String, dynamic>;
  }

  String? _text(File file) {
    try {
      return file.existsSync() ? file.readAsStringSync() : null;
    } catch (_) {
      return null;
    }
  }

  /// Every file in [dir] by name, as text.
  Map<String, String> _files(Directory? dir) {
    final found = <String, String>{};
    try {
      if (dir == null || !dir.existsSync()) return found;
      for (final entry in dir.listSync()) {
        if (entry is! File) continue;
        final text = _text(entry);
        if (text != null) found[entry.uri.pathSegments.last] = text;
      }
    } catch (_) {
      // A folder that will not list has nothing to offer.
    }
    return found;
  }

  /// Make [dir] hold exactly [files]: write each, and remove what is not
  /// among them. A name that could climb out of the folder is skipped,
  /// since these names may have come from the server.
  void _place(Directory? dir, Object? files) {
    if (dir == null || files is! Map) return;
    try {
      dir.createSync(recursive: true);
      final wanted = <String>{};
      for (final MapEntry(:key, :value) in files.entries) {
        if (key is! String || value is! String || !_safeName(key)) continue;
        wanted.add(key);
        final file = File('${dir.path}${Platform.pathSeparator}$key');
        if (_text(file) != value) writeWhole(file, value);
      }
      for (final entry in dir.listSync()) {
        if (entry is File && !wanted.contains(entry.uri.pathSegments.last)) {
          entry.deleteSync();
        }
      }
    } catch (_) {
      // What could be written was.
    }
  }

  void _apply(Map<String, dynamic> settings, Iterable<ProfileGroup> groups,
      {bool whole = false}) {
    workspace.keepPresetDock();
    final live = workspace.toJson();
    final before = Workspace.placedPanels(live['dock']);
    final dock = workspace.dock;
    final preset = workspace.activePreset;
    final borrowed = workspace.borrowed;
    final back = workspace.holdDock();
    var layout = false;
    for (final group in groups) {
      final data = settings[group.name];
      if (data is! Map<String, dynamic>) continue;
      for (final key in group.keys) {
        if (!data.containsKey(key)) continue;
        if (key == 'interface' &&
            data[key] is Map &&
            live[key] is Map<String, dynamic>) {
          final here = live[key] as Map<String, dynamic>;
          live[key] = {
            for (final MapEntry(:key, :value)
                in (data[key] as Map).cast<String, dynamic>().entries)
              if (!_scaleKeys.contains(key)) key: value,
            for (final key in _scaleKeys)
              if (here.containsKey(key)) key: here[key],
          };
        } else {
          live[key] = data[key];
        }
      }
      switch (group) {
        case ProfileGroup.layout:
          layout = true;
          if (whole || Workspace.placedPanels(live['dock']) != before) {
            for (final key in const ['preset', 'user_workspace']) {
              if (!data.containsKey(key)) live.remove(key);
            }
          }
          if (whole && !data.containsKey('preset_docks')) {
            live.remove('preset_docks');
          }
          _place(Workspace.userWorkspaceDir(), data['workspaces']);
        case ProfileGroup.library:
          for (final (file, text) in [
            (CustomEasings.storeFile(), data['easings']),
            (SavedGradients.storeFile(), data['gradients']),
          ]) {
            final held = _text(file);
            final next = text is String
                ? text
                : whole && held != null
                    ? '[]'
                    : held;
            if (next != null && next != held) _writeText(file, next);
          }
          CustomEasings.reload();
          SavedGradients.reload();
        default:
      }
    }
    _applying = true;
    try {
      // Through text and back for the same reason as reading out: the
      // settings file is read as decoded JSON and nothing else.
      workspace.loadUserWorkspaces();
      workspace.applyJson(jsonDecode(jsonEncode(live)) as Map<String, dynamic>);
      if (whole && workspace.keymapJson == null && settings['shortcuts'] is Map) {
        final preferences = settings['preferences'];
        if (preferences is Map && preferences['interface'] is Map) {
          workspace.earlierShortcuts =
              !(preferences['interface'] as Map).containsKey('speech_model');
        }
      }
      // Reading settings in fronts the Project panel, as a launch does.
      // Unless the layout itself changed, the panels stay as they were.
      if (!layout) {
        back();
        workspace.dock = dock;
      } else if (borrowed && !whole) {
        workspace.borrowDock(dock, saved: preset?.name ?? '');
      }
      workspace.recompose();
      workspace.save();
      afterApply();
    } finally {
      _applying = false;
    }
  }

  Map<String, dynamic>? _read(File file) {
    try {
      final j = jsonDecode(file.readAsStringSync());
      return j is Map<String, dynamic> ? j : null;
    } catch (_) {
      return null;
    }
  }

  void _write(File file, Object? data) => _writeText(file, _pretty.convert(data));

  void _writeText(File file, String text) {
    try {
      file.parent.createSync(recursive: true);
      writeWhole(file, text);
    } catch (_) {
    }
  }

  bool get syncing => current.sync && account.pro;

  void setSync(bool on) {
    current.sync = on;
    _save();
    _noteStatus();
    notifyListeners();
    if (on) unawaited(syncNow());
  }

  void setGroupSync(ProfileGroup group, bool on) {
    on ? current.unsynced.remove(group) : current.unsynced.add(group);
    _save();
    notifyListeners();
    if (on) unawaited(syncNow());
  }

  void _noteStatus() {
    if (!syncing) {
      status = SyncStatus.off;
    } else if (status == SyncStatus.off) {
      status = SyncStatus.idle;
    }
  }

  void _settingsChanged() {
    if (_applying || !syncing) return;
    _settle?.cancel();
    _settle = Timer(const Duration(seconds: 3), syncNow);
  }

  /// Bring this machine and the server level, a group at a time.
  ///
  /// For each group the server's revision is compared with the one last
  /// seen here, and the settings here with what they were then. Nothing new
  /// on either side is nothing to do. New on one side is copied to the
  /// other. New on both is merged setting by setting ([mergeSettings]) and
  /// the result sent back.
  Future<void> syncNow() async {
    if (_gone || !_started || !syncing) return;
    if (_busy) {
      _again = true;
      return;
    }
    _busy = true;
    status = SyncStatus.syncing;
    notifyListeners();
    final profile = current;
    final who = account.account?.id;
    bool moved() =>
        _gone ||
        _switching != null ||
        profile != current ||
        account.account?.id != who;
    try {
      final index = (await account.call('GET', '/v1/sync'))['groups'];
      final seen = _read(_file(profile.id, 'synced')) ?? {};
      // What was seen belongs to one account. Signing this profile in to
      // another starts again from nothing.
      if (seen['account'] != who) seen.clear();
      seen['account'] = who;
      for (final group in ProfileGroup.values) {
        if (profile.unsynced.contains(group)) continue;
        // The profile was switched, the account changed or Lumit is closing
        // while this was under way. What is left belongs to none of them.
        if (moved()) return;
        final theirs = index is Map ? index[group.name] : null;
        final rev = theirs is Map && theirs['rev'] is int
            ? theirs['rev'] as int
            : 0;
        final last = seen[group.name];
        final known = last is Map && last['rev'] is int ? last['rev'] as int : 0;
        final base = last is Map ? last['data'] : null;
        var here = _read1(group);
        final changedHere = base == null || !_same(here, base);
        if (rev == known && !changedHere) continue;

        var send = changedHere;
        var basis = rev;
        if (rev != known) {
          final stored = await account.call('GET', '/v1/sync/${group.name}');
          if (moved()) return;
          here = _read1(group);
          final remote = stored['data'];
          basis = stored['rev'] is int ? stored['rev'] as int : rev;
          if (remote is Map<String, dynamic>) {
            // The first time this profile meets settings already on the
            // server, the server's are taken whole: that is what signing in
            // on a second machine is for. What was here is kept in a file
            // beside the profile in case that was the wrong way round.
            if (base == null) {
              _write(_file(profile.id, 'before-sync.${group.name}'), here);
            }
            final merged = base == null
                ? remote
                : mergeSettings(base, here, remote) as Map<String, dynamic>;
            if (!_same(merged, here)) {
              _apply({group.name: merged}, [group]);
              here = _read1(group);
            }
            send = !_same(here, remote);
          }
        }
        if (send) {
          if (utf8.encode(jsonEncode(here)).length > _groupLimit) continue;
          try {
            final saved = await account.call('PUT', '/v1/sync/${group.name}',
                body: {'base': basis, 'data': here});
            basis = saved['rev'] is int ? saved['rev'] as int : basis + 1;
          } on CloudError catch (e) {
            // Somebody else got there first. The next pass merges with it.
            if (e.status != 409) rethrow;
            _again = true;
            continue;
          }
        }
        seen[group.name] = {'rev': basis, 'data': here};
        _write(_file(profile.id, 'synced'), seen);
      }
      status = SyncStatus.idle;
      lastSynced = DateTime.now();
    } on CloudError catch (e) {
      // Without Pro there is nothing to keep in step, which is not a
      // failure. Anything else is said, and tried again on the next beat.
      status = e.status == 402 ? SyncStatus.off : SyncStatus.failed;
    } catch (_) {
      status = SyncStatus.failed;
    } finally {
      _busy = false;
      if (!_gone) {
        if (profile == current) notifyListeners();
        if (_again) {
          unawaited(Future<void>.delayed(const Duration(seconds: 1), syncNow));
        }
      }
      _again = false;
    }
  }

  @override
  void dispose() {
    _gone = true;
    _settle?.cancel();
    _beat?.cancel();
    if (_started) {
      account.removeListener(_accountChanged);
      workspace.removeListener(_settingsChanged);
    }
    super.dispose();
  }
}
