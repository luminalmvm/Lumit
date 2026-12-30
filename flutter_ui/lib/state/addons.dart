// The addons the user can install, and the one download that installs them.
//
// # In plain terms
//
// A few things Lumit can do want a trained model and the library that runs one.
// Both are large files, they carry other people's licences, and most people
// never need either, so neither ships in the application: they are *addons*,
// listed on their own Settings page and fetched only when somebody presses the
// button (docs/impl/addons.md §5).
//
// This file is that button's working parts. It reads the catalogue, which is a
// single `index.json` in the `lumit-addons` repository. It streams each file the
// chosen addon names, checks every one against the size and digest the
// catalogue published, and then hands the engine the manifest text and the
// paths. The engine does the rest: it unpacks into a staging folder, writes the
// manifest beside the files and renames the folder into place, so a failure
// part way through leaves nothing behind.
//
// **Nothing here starts on its own.** No catalogue is read at launch and no
// file is fetched on a timer. The only network traffic in the whole mechanism
// is a fetch of that one URL, when the Addons page or the speech models window
// opens, and a download of the files it names, on a click. The last catalogue is
// kept to draw at once and with no network, but an install waits for one fetched
// since the page opened. Every collaborator is injected, for the widget tests.
//
// **No English is kept here.** A failure is one of [AddonFailure]; the page
// turns it into a sentence from the .arb. The service holds state, not copy.

import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:crypto/crypto.dart' as crypto;
import 'package:flutter/foundation.dart';

import 'download.dart';
import 'package:lumit_flutter/state/win32.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/win32_web.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// Where the official catalogue lives: one file on the `main` branch of the
/// second repository, read straight rather than through an API, so there is no
/// rate limit and nothing to authenticate.
const String addonCatalogueUrl =
    'https://raw.githubusercontent.com/luminalmvm/lumit-addons/main/index.json';

/// The two kinds of addon (docs/impl/addons.md §2). The runtime is the library
/// every model needs; a model pack is one model and its licence.
enum AddonKind { runtime, model, program }

const blendAddonId = 'blend-import';

enum RuntimeState {
  missing,

  present,

  /// It loaded since Lumit started, and the provider and version are known.
  loaded,

  /// It is installed and would not load. The library's own words are in
  /// [RuntimeStatus.detail].
  failed,
}

/// How far an install has got. The order is the order a successful one walks
/// through them; [done] and [failed] are both endings.
enum AddonStage { idle, checking, downloading, verifying, installing, done, failed }

/// Why the last thing asked for did not happen. Turned into a sentence by the
/// page, never held here as one.
enum AddonFailure {
  network,

  catalogue,

  /// A hand-picked `addon.json` could not be read, or the files it names are
  /// not beside it.
  manifest,

  unsupported,

  incomplete,

  checksum,

  /// The disk has no room for the files.
  room,

  busy,

  refused,

  /// The engine would not delete the folder, which is what happens when the
  /// runtime it holds has already loaded.
  removeRefused,
}

@immutable
class RuntimeStatus {
  final RuntimeState state;

  /// Which execution provider took the session: DirectML, CoreML or CPU. Empty
  /// until it has loaded.
  final String provider;

  /// The library's own version, empty until it has loaded.
  final String version;

  /// The library's own words when it would not load, untranslated, which is
  /// what the detail line is for.
  final String detail;

  final bool nvidia;

  const RuntimeStatus({
    this.nvidia = false,
    this.state = RuntimeState.missing,
    this.provider = '',
    this.version = '',
    this.detail = '',
  });
}

@immutable
class Addon {
  final String id;
  final AddonKind kind;
  final String name;
  final String version;
  final String summary;

  /// The licence as an SPDX expression or a short name, shown as it is given.
  final String licence;
  final String licenceUrl;

  /// Terms the catalogue records beyond the licence itself, in the
  /// catalogue's own words: a training set whose terms differ from the code's,
  /// most often. Shown on the offer's row, before anything is fetched, because
  /// that is when the user is deciding. Empty for most packs.
  final String notes;

  final bool nonCommercial;

  final int sizeBytes;

  /// What a model pack does: `depth`, `matte`, `segmentation`, `synthesis`
  /// or `voice`.
  /// Empty for the runtime.
  final String task;

  /// Set by the engine when a file the manifest names is missing or the wrong
  /// size, so the row can say so instead of the effect failing later.
  final bool broken;

  final List<String> devices;
  final Map<String, dynamic>? manifest;

  const Addon({
    required this.id,
    required this.kind,
    this.name = '',
    this.version = '',
    this.summary = '',
    this.licence = '',
    this.licenceUrl = '',
    this.notes = '',
    this.nonCommercial = false,
    this.sizeBytes = 0,
    this.task = '',
    this.broken = false,
    this.manifest,
    this.devices = const [],
  });

  /// Read one manifest object (docs/impl/addons.md §4). Null when it is not an
  /// object or has no id, which is as far as Dart judges a manifest: the engine
  /// is what refuses a format it does not know or a task it has no code for,
  /// and it does that with the text in front of it.
  static Addon? fromManifest(Object? json, {String? platform}) {
    if (json is! Map<String, dynamic>) return null;
    final id = json['id'];
    if (id is! String || id.isEmpty) return null;
    final model = json['model'];
    final files = platform == null ? null : downloadsFor(json, platform);
    final bytes =
        files?.fold<int>(0, (n, item) => n + AddonService._size(item)) ?? 0;
    return Addon(
      id: id,
      kind: AddonKind.values.asNameMap()[json['kind']] ?? AddonKind.model,
      name: _text(json['name']),
      version: _text(json['version']),
      summary: _text(json['summary']),
      licence: _text(json['licence']),
      licenceUrl: _text(json['licence_url']),
      notes: _text(json['notes']),
      nonCommercial: json['non_commercial'] == true,
      sizeBytes: bytes > 0
          ? bytes
          : json['size'] is num
              ? (json['size'] as num).toInt()
              : 0,
      task: model is Map ? _text(model['task']) : '',
      manifest: json,
    );
  }

  static String _text(Object? value) => value is String ? value : '';
}

typedef AddonLister = List<Addon> Function();

typedef AddonAcceptor = bool Function(String manifest);

/// Handing the engine a manifest and the files it names, for it to unpack and
/// put in place. Throws when the engine refuses.
typedef AddonInstaller = Future<void> Function(
    String manifest, List<String> files);

/// Deleting an installed addon's folder. Throws when the engine refuses.
typedef AddonRemover = void Function(String id);

/// Reading the runtime's state, which is a value the engine already holds.
typedef RuntimeReader = RuntimeStatus Function();

/// Where addons live, as the engine has it, so the two sides cannot disagree
/// about the folder. Null on a machine with no home directory.
typedef AddonsFolder = String? Function();

/// Bytes free where addons are kept, or null when the disk will not say.
typedef AddonSpace = Future<int?> Function();

/// The catalogue, what is installed, and one install at a time.
///
/// One instance while Lumit is running, on [LumitUiState], because the Settings
/// page and anything that links to it are two views of the same answer.
class AddonService extends ChangeNotifier {
  final AddonLister _list;
  final AddonAcceptor _accepts;
  final AddonInstaller _install;
  final AddonRemover _remove;
  final RuntimeReader _readRuntime;
  final AddonsFolder _folderOf;
  final AddonSpace? _space;
  final TextFetcher _fetch;
  final AssetDownloader _download;

  final String platformKey;

  AddonService({
    required AddonLister list,
    required AddonInstaller install,
    required AddonRemover remove,
    required RuntimeReader runtime,
    required AddonsFolder folder,
    AddonSpace? space,
    AddonAcceptor? accepts,
    TextFetcher? fetch,
    AssetDownloader? download,
    String? platformKey,
  })  : _list = list,
        _accepts = accepts ?? ((_) => true),
        _install = install,
        _remove = remove,
        _readRuntime = runtime,
        _folderOf = folder,
        _space = space,
        _fetch = fetch ?? fetchText,
        _download = download ?? downloadAsset,
        platformKey = platformKey ?? defaultPlatformKey();

  List<Addon> _entries = const [];
  List<Addon> _installed = const [];
  RuntimeStatus _runtime = const RuntimeStatus();
  AddonStage _stage = AddonStage.idle;
  AddonFailure? _failure;
  double _fraction = 0;
  String? _working;
  String? _folder;
  bool _cancelRequested = false;

  Future<void>? _checking;
  bool _fresh = false;
  DateTime? _listedOn;
  AddonFailure? _listFailure;

  final List<String> _waiting = [];
  final Map<String, AddonFailure> _failed = {};
  bool _serving = false;
  String? _current;

  /// The bytes in hand, and those the same press fetches either side of them.
  int _part = 0;
  int _before = 0;
  int _after = 0;

  List<Addon> get entries => _entries;

  bool get fresh => _fresh;

  bool get checking => _checking != null;

  AddonFailure? get listFailure => _listFailure;

  DateTime? get listedOn => _listedOn;

  bool isWaiting(String id) => _waiting.contains(id);

  bool isComing(String id) => _current == id || _working == id;

  AddonFailure? failureOf(String id) => _failed[id];

  int get fetched => _before + (_fraction * _part).round();

  int get toFetch => _before + _part + _after;

  /// What the engine found in the addons folder, as of the last [refresh].
  List<Addon> get installed => _installed;

  /// The state of the model runtime, as of the last [refresh].
  RuntimeStatus get runtime => _runtime;

  AddonStage get stage => _stage;

  AddonFailure? get failure => _failure;

  /// How far the download has got, 0 to 1. Zero at every other stage.
  double get fraction => _fraction;

  String? get working => _working;

  String? get finished => _stage == AddonStage.done ? _finished : null;
  String? _finished;

  /// The addons folder, for the row that reveals it. Read on [refresh] rather
  /// than on demand, because the page must not cross the bridge to draw itself.
  String? get folder => _folder;

  bool get busy => _stage == AddonStage.checking || installing;

  bool get installing =>
      _stage == AddonStage.downloading ||
      _stage == AddonStage.verifying ||
      _stage == AddonStage.installing;

  Addon? get runtimeInstalled =>
      _firstOrNull(_installed.where((a) => a.kind == AddonKind.runtime));

  bool get hasRuntime =>
      runtime.state != RuntimeState.missing && runtimeInstalled?.broken != true;

  bool get runtimeInUse => runtime.state == RuntimeState.loaded;

  bool get runtimeUpdate {
    final installed = runtimeInstalled;
    final offered = runtimeOffered;
    if (installed == null || offered == null || runtimeDownload == 0) {
      return false;
    }
    if (installed.broken) return true;
    if (installed.version == offered.version) return false;
    if (_acceleration != null && _cuda(offered, platformKey) == null) {
      return false;
    }
    return true;
  }

  Map<String, dynamic>? get _acceleration =>
      _cuda(runtimeInstalled, platformKey);

  bool get changingCuda => _working == 'runtime.cuda';

  bool get cudaInstalled => _acceleration?['enabled'] == true;

  bool get showCuda =>
      _acceleration != null && (cudaInstalled || runtime.nvidia);

  String get cudaLicence => _acceleration?['licence_url'] as String? ?? '';

  int get cudaBytes => _acceleration?['installed_bytes'] as int? ?? 0;

  int get cudaDownload =>
      _cudaFiles(_acceleration).fold(0, (n, d) => n + _size(d));

  int runtimeBytes(Addon addon) =>
      _platform(addon.manifest, platformKey)?['installed_bytes'] as int? ?? 0;

  Map<String, dynamic>? _installManifest(Addon? entry) {
    final manifest = entry?.manifest;
    if (entry == null ||
        manifest == null ||
        entry.kind != AddonKind.runtime ||
        !cudaInstalled) {
      return manifest;
    }
    return _withCuda(manifest, true);
  }

  int get runtimeDownload {
    final manifest = _installManifest(runtimeOffered);
    if (manifest == null) return 0;
    return downloadsFor(manifest, platformKey)
            ?.fold<int>(0, (n, d) => n + _size(d)) ??
        0;
  }

  Map<String, dynamic>? _withCuda(Map<String, dynamic> manifest, bool enabled) {
    final block = _platform(manifest, platformKey);
    final cuda = block?['cuda'];
    if (block == null || cuda is! Map<String, dynamic>) return null;
    return {
      ...manifest,
      'platforms': {
        ...manifest['platforms'] as Map<String, dynamic>,
        platformKey: {
          ...block,
          'cuda': {...cuda, 'enabled': enabled},
        },
      },
    };
  }

  Future<void> setCuda(bool enabled) async {
    final entry = runtimeInstalled;
    if (installing ||
        runtimeInUse ||
        entry == null ||
        entry.manifest == null ||
        !showCuda ||
        (enabled && !runtime.nvidia)) {
      _refuse(AddonFailure.refused);
      return;
    }
    if (cudaInstalled == enabled) return;
    final manifest = _withCuda(entry.manifest!, enabled);
    if (manifest == null) return;
    await _fetchAndInstall(
        entry, manifest, enabled ? _cudaFiles(_acceleration) : const [],
        acceleration: true);
  }

  Addon? get runtimeOffered =>
      _firstOrNull(_entries.where((a) => a.kind == AddonKind.runtime));

  List<Addon> get packs =>
      [for (final a in _installed) if (a.kind != AddonKind.runtime) a];

  /// What the catalogue offers, and what is installed that it does not list.
  /// Nothing is offered when this machine has no runtime and the catalogue has
  /// none for it, as on an Intel Mac.
  List<Addon> get listed => [
        for (final e in _entries)
          if (e.kind != AddonKind.runtime &&
              (canRun(e) || installedById(e.id) != null))
            e,
        for (final pack in packs)
          if (!_entries.any((e) => e.id == pack.id)) pack,
      ];

  bool runsAlone(Addon offer) => offer.kind == AddonKind.program || hasRuntime;

  bool canRun(Addon offer) => runsAlone(offer) || runtimeOffered != null;

  bool offers(String id) {
    final offer = _firstOrNull(_entries.where((e) => e.id == id));
    if (offer == null || !canRun(offer)) return false;
    final here = installedById(id);
    return here == null || here.version != offer.version || here.broken;
  }

  Addon? installedById(String id) =>
      _firstOrNull(_installed.where((a) => a.id == id));

  /// Re-read what the engine knows: the scan, the runtime and the folder.
  /// Called when the page comes forward and after every install or removal.
  void refresh() {
    _installed = _list();
    _runtime = _readRuntime();
    _folder = _folderOf();
    _sweepDownloads();
    notifyListeners();
  }

  /// Throw away what a run that died part way left behind.
  ///
  /// The engine sweeps its own staging folder on every scan; `.downloads` is
  /// this side's and nothing else ever looks in it, so a crash or a power cut
  /// in the middle of a fetch would otherwise leave a few hundred megabytes in
  /// the user's data folder for good. Never while something is in flight here,
  /// nor for a day after a write, as it is carried on from until then.
  void _sweepDownloads() {
    final root = _folder;
    if (root == null || busy) return;
    try {
      final folder = Directory('$root${Platform.pathSeparator}.downloads');
      if (!folder.existsSync()) return;
      final recent = DateTime.now().subtract(const Duration(days: 1));
      for (final left in folder.listSync().whereType<Directory>()) {
        final files = left.listSync();
        if (files.any((f) => f.statSync().modified.isAfter(recent))) continue;
        left.deleteSync(recursive: true);
      }
    } catch (_) {
      // A file the system will not let go of is not worth a sentence about it;
      // the next time the page is opened it goes.
    }
  }

  File? get _kept {
    final root = _folder ?? _folderOf();
    return root == null
        ? null
        : File('$root${Platform.pathSeparator}.catalogue.json');
  }

  void recall() {
    _fresh = false;
    if (_entries.isNotEmpty) return;
    try {
      final kept = _kept;
      if (kept == null || !kept.existsSync()) return;
      final found = parseCatalogue(kept.readAsStringSync(),
          platformKey: platformKey, accepts: _accepts);
      if (found == null) return;
      _entries = found;
      _listedOn = kept.lastModifiedSync();
      notifyListeners();
    } catch (_) {
    }
  }

  void _keep(String text) {
    final kept = _kept;
    if (kept == null) return;
    try {
      kept.parent.createSync(recursive: true);
      File('${kept.path}.new')
        ..writeAsStringSync(text)
        ..renameSync(kept.path);
    } catch (_) {
    }
  }

  void open() {
    refresh();
    recall();
    unawaited(check());
  }

  Future<void> check() =>
      _checking ??= _check().whenComplete(() {
        _checking = null;
        notifyListeners();
      });

  Future<void> _check() async {
    _listFailure = null;
    // An install in hand, or one begun meanwhile, keeps the stage.
    if (!installing) {
      _stage = AddonStage.checking;
      _failure = null;
    }
    notifyListeners();

    void gone(AddonFailure why) {
      _listFailure = why;
      if (_stage == AddonStage.checking) _fail(why);
    }

    final String text;
    try {
      text = await _fetch(Uri.parse(addonCatalogueUrl));
    } catch (_) {
      return gone(AddonFailure.network);
    }
    final found =
        parseCatalogue(text, platformKey: platformKey, accepts: _accepts);
    if (found == null) return gone(AddonFailure.catalogue);
    _entries = found;
    _fresh = true;
    _listedOn = DateTime.now();
    _keep(text);
    if (_stage == AddonStage.checking) _stage = AddonStage.idle;
    refresh();
  }

  Future<void> queue(String id) async {
    if (isWaiting(id) || isComing(id)) return;
    _failed.remove(id);
    _waiting.add(id);
    notifyListeners();
    if (_serving) return;
    _serving = true;
    try {
      while (_waiting.isNotEmpty) {
        if (installing) {
          await _settled();
        } else if (!_fresh) {
          await check();
          if (_fresh) continue;
          for (final id in _waiting) {
            _failed[id] = _listFailure ?? AddonFailure.network;
          }
          _waiting.clear();
        } else {
          await _serve(_waiting.removeAt(0));
        }
        notifyListeners();
      }
    } finally {
      _serving = false;
    }
  }

  Future<void> _serve(String id) async {
    _current = id;
    try {
      await install(id);
    } catch (_) {
      _fail(AddonFailure.refused);
    } finally {
      _current = null;
      _before = _after = 0;
    }
    if (_stage == AddonStage.failed) {
      _failed[id] = _failure ?? AddonFailure.refused;
    }
  }

  Future<void> _settled() async {
    final over = Completer<void>();
    void look() {
      if (!installing && !over.isCompleted) over.complete();
    }

    addListener(look);
    await over.future;
    removeListener(look);
  }

  void stop(String id) {
    if (_waiting.remove(id)) {
      notifyListeners();
    } else if (isComing(id)) {
      cancel();
    }
  }

  Future<void> install(String id) async {
    if (installing) {
      _refuse(AddonFailure.busy);
      return;
    }
    if (!_fresh) {
      _cancelRequested = false;
      await check();
      if (!_fresh) return;
      if (installing) {
        _refuse(AddonFailure.busy);
        return;
      }
      if (_cancelRequested) {
        _idle();
        return;
      }
    }
    final entry = _firstOrNull(_entries.where((a) => a.id == id));
    final manifest = _installManifest(entry);
    if (entry == null || manifest == null) {
      _fail(AddonFailure.refused);
      return;
    }
    final downloads = downloadsFor(manifest, platformKey);
    if (downloads == null || downloads.isEmpty) {
      _fail(AddonFailure.unsupported);
      return;
    }
    if (entry.kind == AddonKind.model &&
        !hasRuntime &&
        runtimeOffered != null) {
      final first = runtimeDownload;
      _after = _whole(downloads);
      await install(runtimeOffered!.id);
      _after = 0;
      if (!hasRuntime || _stage != AddonStage.done) return;
      _before = first;
    }
    await _fetchAndInstall(entry, manifest, downloads);
    _before = 0;
  }

  /// Install a pack that is not in the catalogue, from an `addon.json` the user
  /// picked with the files it names beside it. This is how a machine with no
  /// network, or a pack Lumit does not list, gets one.
  ///
  /// The engine is handed a manifest whose downloads are those files, each with
  /// the digest and length it actually has, so the same copy and the same
  /// checks happen as for a catalogue install.
  Future<void> installFromFile(String path) async {
    if (installing) {
      _refuse(AddonFailure.busy);
      return;
    }
    final file = File(path);
    Addon? entry;
    try {
      entry = Addon.fromManifest(jsonDecode(file.readAsStringSync()));
    } catch (_) {
      entry = null;
    }
    final manifest = entry?.manifest;
    if (entry == null || manifest == null) {
      _fail(AddonFailure.manifest);
      return;
    }
    final List<String> names;
    try {
      names = packFileNames(manifest, platformKey);
    } catch (_) {
      _fail(AddonFailure.manifest);
      return;
    }
    if (names.isEmpty) {
      _fail(AddonFailure.unsupported);
      return;
    }
    final beside = [
      for (final name in names)
        File('${file.parent.path}${Platform.pathSeparator}$name')
    ];
    if (beside.any((f) => !f.existsSync())) {
      _fail(AddonFailure.manifest);
      return;
    }

    _working = entry.id;
    _failure = null;
    _fraction = 0;
    _stage = AddonStage.installing;
    notifyListeners();

    final downloads = <Map<String, dynamic>>[];
    try {
      if (entry.kind == AddonKind.program) {
        final download = downloadsFor(manifest, platformKey)!.single;
        final problem = await verifySha256(beside.single,
            sha256: download['sha256'] as String, size: _size(download));
        if (problem != null) {
          _fail(problem == verifyChecksum
              ? AddonFailure.checksum
              : AddonFailure.incomplete);
          return;
        }
        await _handOver(manifest, [beside.single.path], discard: const []);
        return;
      }
      for (var i = 0; i < beside.length; i++) {
        final digest = await crypto.sha256.bind(beside[i].openRead()).first;
        downloads.add(<String, dynamic>{
          'url': beside[i].uri.toString(),
          'sha256': digest.toString(),
          'size': beside[i].lengthSync(),
          'unpack': 'file',
          'dest': names[i],
        });
      }
    } catch (_) {
      _fail(AddonFailure.manifest);
      return;
    }
    final cuda = _cuda(entry, platformKey);
    final local = <String, dynamic>{
      ...manifest,
      'platforms': <String, dynamic>{
        if (cuda != null && cuda['enabled'] != true)
          platformKey: {
            'downloads': downloads,
            'installed_bytes': downloads.fold<int>(0, (n, d) => n + _size(d)),
            'cuda': cuda,
          }
        else
          'any': <String, dynamic>{'downloads': downloads},
      },
    };
    await _handOver(local, [for (final f in beside) f.path], discard: const []);
  }

  /// Delete an installed addon. The engine removes the folder; the row goes
  /// with the re-read that follows.
  void remove(String id) {
    if (!canRemove(id)) {
      _refuse(AddonFailure.busy);
      return;
    }
    _failure = null;
    try {
      _remove(id);
      _failed.remove(id);
      if (!busy) _stage = AddonStage.idle;
    } catch (_) {
      installing
          ? _refuse(AddonFailure.removeRefused)
          : _fail(AddonFailure.removeRefused);
    }
    refresh();
  }

  /// Not the one being installed, nor the runtime under an install.
  bool canRemove(String id) =>
      !isComing(id) &&
      (!installing ||
          _stage != AddonStage.installing && id != runtimeInstalled?.id);

  /// Abandon the download in flight. It stops between chunks and the partial
  /// file goes; the offer stands, because nothing about the addon has changed.
  void cancel() {
    if (_stage == AddonStage.installing) return;
    _cancelRequested = true;
  }

  Future<int?> space() async => _space?.call();

  Future<bool> hasRoom(int bytes) async => bytes <= (await space() ?? bytes);

  /// ENOSPC, and Windows' two names for it.
  static bool _diskFull(Object e) =>
      e is FileSystemException &&
      const {28, 39, 112}.contains(e.osError?.errorCode);

  Future<void> _fetchAndInstall(
    Addon entry,
    Map<String, dynamic> manifest,
    List<Map<String, dynamic>> downloads, {
    bool acceleration = false,
  }) async {
    final root = _folderOf();
    if (root == null) {
      _fail(AddonFailure.refused);
      return;
    }
    final sep = Platform.pathSeparator;
    final folder = Directory('$root$sep.downloads$sep${entry.id}');

    _working = acceleration ? 'runtime.cuda' : entry.id;
    _cancelRequested = false;
    _failure = null;
    _fraction = 0;
    _stage = AddonStage.downloading;
    notifyListeners();

    final files = <File>[];
    try {
      await folder.create(recursive: true);
      final whole = _part = _whole(downloads);
      var here = 0;
      for (var i = 0; i < downloads.length; i++) {
        final started = File('${folder.path}$sep$i');
        if (downloads[i]['sha256'] is! String) continue;
        final bytes = await downloadedBytes(started);
        if (bytes <= _size(downloads[i])) here += bytes;
      }
      final unpacked =
          entry.kind == AddonKind.program ? runtimeBytes(entry) : 0;
      final room = await hasRoom(whole - here + unpacked + _after);
      if (_cancelRequested) {
        _idle();
        return;
      }
      if (!room) {
        _fail(AddonFailure.room);
        return;
      }
      var behind = 0;
      for (var i = 0; i < downloads.length; i++) {
        final download = downloads[i];
        final url = download['url'];
        if (url is! String || url.isEmpty) {
          _discard(files);
          _fail(AddonFailure.catalogue);
          return;
        }
        final file = File('${folder.path}$sep$i');
        files.add(file);

        final digest = download['sha256'] is String
            ? download['sha256'] as String
            : null;
        if (digest == null) discardDownload(file);
        var carryingOn = downloadStarted(file);
        while (true) {
          _stage = AddonStage.downloading;
          notifyListeners();
          await _download(
            Uri.parse(url),
            file,
            onProgress: (received, total) {
              final expected = whole > 0 ? whole : (total > 0 ? total : 0);
              final fraction =
                  expected > 0 ? (behind + received) / expected : 0.0;
              final was = (_fraction * 100).round();
              _fraction = fraction.clamp(0.0, 1.0).toDouble();
              // Once per whole per cent, not once per chunk: every listener
              // rebuild costs far more than a chunk does, and no bar reads finer.
              if ((_fraction * 100).round() != was) notifyListeners();
            },
            cancelled: () => _cancelRequested,
          );
          if (_cancelRequested) {
            _discard(files);
            _idle();
            return;
          }

          _stage = AddonStage.verifying;
          notifyListeners();
          final problem =
              await verifySha256(file, sha256: digest, size: _size(download));
          if (_cancelRequested) {
            _discard(files);
            _idle();
            return;
          }
          if (problem == null) break;
          // What a power cut left may be spoilt, so it is fetched whole once.
          if (carryingOn) {
            carryingOn = false;
            discardDownload(file);
            continue;
          }
          _discard(files);
          _fail(problem == verifyChecksum
              ? AddonFailure.checksum
              : AddonFailure.incomplete);
          return;
        }
        behind += _size(download);
      }
    } catch (e) {
      if (_cancelRequested || e is FileSystemException) _discard(files);
      if (_cancelRequested) {
        _idle();
        return;
      }
      _fail(_diskFull(e) ? AddonFailure.room : AddonFailure.network);
      return;
    }

    await _handOver(manifest, [for (final f in files) f.path], discard: files);
  }

  /// Hand the engine the manifest and the paths, then put the page back
  /// together. The temporary files go whatever the answer is: the engine has
  /// copied what it needed by the time it returns.
  Future<void> _handOver(
    Map<String, dynamic> manifest,
    List<String> paths, {
    required List<File> discard,
  }) async {
    _stage = AddonStage.installing;
    _fraction = 1;
    notifyListeners();
    try {
      await _install(jsonEncode(manifest), paths);
    } catch (_) {
      _discard(discard);
      _fail(AddonFailure.refused);
      return;
    }
    _discard(discard);
    _stage = AddonStage.done;
    _finished = _working;
    _failed.remove(_working);
    // A press turned down while this one ran has had its say by now, and the
    // line under the Check row belongs to what just happened.
    _failure = null;
    _working = null;
    refresh();
  }

  void _idle() {
    _stage = AddonStage.idle;
    _fraction = 0;
    _working = null;
    _failure = null;
    notifyListeners();
  }

  void _fail(AddonFailure why) {
    _stage = AddonStage.failed;
    _failure = why;
    _fraction = 0;
    _working = null;
    notifyListeners();
  }

  /// A press turned down without disturbing what is already running.
  void _refuse(AddonFailure why) {
    _failure = why;
    notifyListeners();
  }

  void _discard(List<File> files) => files.forEach(discardDownload);

  static int _whole(List<Map<String, dynamic>> downloads) =>
      downloads.fold(0, (sum, d) => sum + _size(d));

  static int _size(Map<String, dynamic> download) =>
      download['size'] is num ? (download['size'] as num).toInt() : 0;

  static T? _firstOrNull<T>(Iterable<T> of) {
    for (final item in of) {
      return item;
    }
    return null;
  }
}

/// Which platform block this machine reads: `windows-x86_64`,
/// `macos-aarch64`, `macos-x86_64` or `linux-x86_64`
/// (docs/impl/addons.md §4). `Abi` is where Dart says both halves at once.
String defaultPlatformKey() {
  final parts = abiName().split('_');
  if (parts.length < 2) return parts.first;
  final architecture = switch (parts.last) {
    'x64' => 'x86_64',
    'arm64' => 'aarch64',
    final other => other,
  };
  return '${parts.first}-$architecture';
}

/// Read the catalogue: `{ "format": 1, "addons": [ <manifest>, ... ], "programs": [ ... ] }`.
///
/// Null when it is not that shape at all, which the page reports as a
/// catalogue this build cannot read. Entries with nothing for [platformKey] are
/// left out rather than listed with a button that could not work, and so are
/// the ones a listed entry supersedes.
List<Addon>? parseCatalogue(
  String text, {
  required String platformKey,
  AddonAcceptor? accepts,
}) {
  Object? json;
  try {
    json = jsonDecode(text);
  } catch (_) {
    return null;
  }
  if (json is! Map<String, dynamic>) return null;
  final addons = json['addons'];
  if (addons is! List) return null;
  final programs = json['programs'];
  final out = <Addon>[];
  for (final raw in [...addons, if (programs is List) ...programs]) {
    final addon = Addon.fromManifest(raw, platform: platformKey);
    if (addon == null || _cuda(addon, platformKey)?['enabled'] == true) {
      continue;
    }
    final downloads = downloadsFor(addon.manifest!, platformKey);
    if (downloads == null || downloads.isEmpty) continue;
    if (accepts != null && !accepts(jsonEncode(addon.manifest))) continue;
    out.add(addon);
  }
  // A pack that names others in `supersedes` takes their place for every
  // build that can read it, so only older builds keep being offered the old
  // ones. An installed pack is untouched: this only trims the offer.
  final replaced = <String>{
    for (final addon in out)
      if (addon.manifest!['supersedes'] case final List old)
        ...old.whereType<String>(),
  };
  return [
    for (final addon in out)
      if (!replaced.contains(addon.id)) addon,
  ];
}

Map<String, dynamic>? _platform(Map<String, dynamic>? manifest, String key) {
  final platforms = manifest?['platforms'];
  if (platforms is! Map) return null;
  final block = platforms[key] ?? platforms['any'];
  return block is Map<String, dynamic> ? block : null;
}

Map<String, dynamic>? _cuda(Addon? addon, String key) {
  final value = _platform(addon?.manifest, key)?['cuda'];
  return value is Map<String, dynamic> ? value : null;
}

List<Map<String, dynamic>> _cudaFiles(Map<String, dynamic>? cuda) {
  final files = cuda?['downloads'];
  return files is List ? files.whereType<Map<String, dynamic>>().toList() : [];
}

/// The downloads a manifest lists for [platformKey], falling back to its `any`
/// block. Null when it has neither.
List<Map<String, dynamic>>? downloadsFor(
    Map<String, dynamic> manifest, String platformKey) {
  final block = _platform(manifest, platformKey);
  final downloads = block?['downloads'];
  if (downloads is! List) return null;
  final cuda = block?['cuda'];
  return [
    ...downloads.whereType<Map<String, dynamic>>(),
    if (cuda is Map<String, dynamic> && cuda['enabled'] == true)
      ..._cudaFiles(cuda),
  ];
}

/// The files a manifest puts in the addon's folder: every download's `dest`,
/// and every name a zip or tar.gz download takes out of its archive.
List<String> packFileNames(Map<String, dynamic> manifest, String platformKey) {
  final out = <String>[];
  for (final download in downloadsFor(manifest, platformKey) ?? const []) {
    final dest = download['dest'];
    if (dest is String && dest.isNotEmpty) out.add(dest);
    if (download['unpack'] == 'folder') {
      out.add(Uri.parse(download['url'] as String).pathSegments.last);
    }
    final entries = download['entries'];
    if (entries is Map) {
      for (final name in entries.values) {
        if (name is String && name.isNotEmpty) out.add(name);
      }
    }
  }
  return out;
}
