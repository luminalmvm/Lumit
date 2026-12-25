// The extensions installed on this machine, as the interface knows them.
//
// The engine owns the folder and judges every manifest. This holds the list
// it gave, the gestures that change it, and the two things about an
// extension that are the interface's own: which dock pane it is shown in,
// and which folders the person has let it watch.

import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart'
    show effectSchema;
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show finishPluginScan, rescanPlugins;
import 'package:lumit_flutter/src/rust/api/extensions.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/workspace.dart';

class ExtensionService extends ChangeNotifier {
  final Workspace _workspace;

  ExtensionService(this._workspace) {
    extensionPaneTitle = (slot) => inSlot(slot)?.name;
    refresh();
  }

  List<BridgeExtension> installed = const [];

  /// The ones with a panel of their own. One that carries only effects has
  /// no pane.
  Iterable<BridgeExtension> get panels => installed.where((e) => e.panel);

  BridgeExtensionFolders scanFolders =
      const BridgeExtensionFolders(machine: [], extra: []);

  bool busy = false;

  /// Moves on whenever an extension is installed over itself, so its panel
  /// loads the new page.
  int generation = 0;

  int silentPlugins = 0;
  bool scanningPlugins = false;
  VoidCallback? onPluginsFound;
  VoidCallback? onPluginsSilent;

  Future<void> finishPlugins() => _pluginScan(() async => 0);

  Future<void> scanPluginsAgain() => _pluginScan(
      () async => (await rescanPlugins(again: true)).registered.length);

  Future<void> _pluginScan(Future<int> Function() first) async {
    if (scanningPlugins) return;
    scanningPlugins = true;
    notifyListeners();
    var found = 0;
    var news = false;
    try {
      await effectSchema.scanned(() async {
        found = await first();
        if (found > 0) onPluginsFound?.call();
        final rest = await finishPluginScan();
        found += rest.registered.length;
        silentPlugins = rest.late_;
        news = rest.newlySilent;
      });
      if (found > 0) onPluginsFound?.call();
    } catch (_) {
      // No engine to ask, as in a widget test.
    }
    scanningPlugins = false;
    notifyListeners();
    if (news) onPluginsSilent?.call();
  }

  int _reads = 0;

  /// Read the folder again. A read overtaken by a later one is dropped.
  Future<void> refresh() async {
    final read = ++_reads;
    List<BridgeExtension> list;
    BridgeExtensionFolders? folders;
    try {
      list = await extensionList();
      folders = await extensionFolders();
    } catch (_) {
      // No engine to ask, as in a widget test.
      list = const [];
    }
    if (read != _reads) return;
    installed = list;
    if (folders != null) scanFolders = folders;
    notifyListeners();
  }

  Future<void> _effectsChanged() {
    effectSchema.forget();
    return refresh();
  }

  /// The pane an extension is shown in: its `Panel.extension` instance
  /// number. Given out once and kept, so a saved arrangement still means
  /// the same extension after another is installed or removed.
  int slot(String id) {
    final slots = _workspace.extensionSlots;
    final kept = slots[id];
    if (kept != null) return kept;
    var free = 1;
    while (slots.containsValue(free)) {
      free++;
    }
    _workspace.setExtensionSlot(id, free);
    return free;
  }

  PaneId pane(String id) => (panel: Panel.extension, instance: slot(id));

  BridgeExtension? inSlot(int slot) {
    for (final extension in panels) {
      if (_workspace.extensionSlots[extension.id] == slot) return extension;
    }
    return null;
  }

  (BridgeExtension, BridgeExtensionEffect)? carrying(String matchName) {
    for (final extension in installed) {
      for (final effect in extension.effects) {
        if (effect.matchName == matchName) return (extension, effect);
      }
    }
    return null;
  }

  Set<String> folders(String id) => {...?_workspace.extensionFolders[id]};

  void setFolders(String id, Set<String> folders) =>
      _workspace.setExtensionFolders(id, folders.toList());

  /// What the extension in [folder] says about itself and asks to be
  /// allowed. Nothing is installed.
  Future<BridgeExtensionOutcome> inspect(String folder) async {
    try {
      return await extensionInspect(folder: folder);
    } catch (_) {
      return const BridgeExtensionOutcome.failed();
    }
  }

  Future<BridgeExtensionOutcome> install(String folder) async {
    if (busy) return const BridgeExtensionOutcome.busy();
    busy = true;
    notifyListeners();
    BridgeExtensionOutcome outcome;
    try {
      outcome = await extensionInstall(folder: folder);
    } catch (_) {
      outcome = const BridgeExtensionOutcome.failed();
    }
    busy = false;
    if (outcome is BridgeExtensionOutcome_Ready) generation++;
    await _effectsChanged();
    return outcome;
  }

  /// What the `.lfx` package at [path] holds and asks to be allowed.
  /// Nothing is unpacked.
  Future<BridgeExtensionOutcome> inspectPackage(String path) async {
    try {
      return await extensionInspectPackage(path: path);
    } catch (_) {
      return const BridgeExtensionOutcome.failed();
    }
  }

  Future<BridgeExtensionOutcome> installPackage(String path,
      {String? folder}) async {
    if (busy) return const BridgeExtensionOutcome.busy();
    busy = true;
    notifyListeners();
    BridgeExtensionOutcome outcome;
    try {
      outcome = await extensionInstallPackage(path: path, folder: folder);
    } catch (_) {
      outcome = const BridgeExtensionOutcome.failed();
    }
    busy = false;
    if (outcome is BridgeExtensionOutcome_Ready) generation++;
    await _effectsChanged();
    return outcome;
  }

  Future<BridgeExtensionOutcome> makePackage(String folder, String out) async {
    if (busy) return const BridgeExtensionOutcome.busy();
    busy = true;
    notifyListeners();
    BridgeExtensionOutcome outcome;
    try {
      outcome = await extensionMakePackage(folder: folder, out: out);
    } catch (_) {
      outcome = const BridgeExtensionOutcome.failed();
    }
    busy = false;
    await _effectsChanged();
    return outcome;
  }

  /// Register what the folders carry now and read them again, so an
  /// extension another Lumit installed is picked up.
  Future<void> rescan() async {
    try {
      await extensionRescan();
    } catch (_) {
      // No engine to ask, as in a widget test.
    }
    await _effectsChanged();
  }

  Future<bool> addFolder(String folder) async {
    var added = false;
    try {
      added = await extensionAddFolder(folder: folder);
    } catch (_) {
    }
    await _effectsChanged();
    return added;
  }

  /// Stop scanning a folder the person added. Nothing in it is deleted.
  Future<void> removeFolder(String folder) async {
    try {
      await extensionRemoveFolder(folder: folder);
    } catch (_) {
    }
    await _effectsChanged();
  }

  /// Remove an extension. What its page stored, and the folders picked for
  /// it, stay for if it is installed again.
  Future<BridgeExtensionRemoval> remove(String id) async {
    var removed = BridgeExtensionRemoval.failed;
    try {
      removed = await extensionRemove(id: id);
    } catch (_) {
    }
    await _effectsChanged();
    return removed;
  }
}
