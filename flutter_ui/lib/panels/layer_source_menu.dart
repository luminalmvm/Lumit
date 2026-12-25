import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/layer_edit.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';

import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry, PickListEntry;
import '../shell/menu_layer_frb.dart' show selectedEntries;
import '../state/file_dialogs.dart';
import '../state/layer_edits.dart';

bool canReplaceSource(BridgeLayerEntry entry) =>
    !entry.info.switches.locked && entry.info.source != null;

/// The row, its list read as it opens: the menu bar rebuilds on every edit, and
/// walking the project is no part of that.
class ReplaceSourceEntry extends PickListEntry {
  final List<MenuEntry> Function() _rows;
  List<MenuEntry>? _read;

  ReplaceSourceEntry(List<MenuEntry> Function() rows)
      : _rows = rows,
        super(l10n.menuReplaceSource, const []);

  @override
  List<MenuEntry> get children => _read ??= _rows();
}

void replaceLayerSources(LumitState app, CompositionReference? comp,
    List<BridgeLayerEntry> targets, ItemReference item, int? revision) {
  if (comp == null || targets.isEmpty) return;
  if (targets.every((entry) => entry.info.source == item)) return;
  final edited = editLayers(app, comp, targets.map((e) => e.layer),
      BridgeLayerEdit.replaceSource(item: item), revision);
  if (edited == null) return;
  if (item is ItemReference_Solid &&
      targets.any((entry) => entry.info.retime != null)) {
    app.postNotice(l10n.replaceSourceRetimeRemoved);
  }
  app.notifyDocumentChanged();
}

Iterable<ItemReference> _sources(List<ItemReference> roots) sync* {
  for (final item in roots) {
    if (item case ItemReference_Folder(:final field0)) {
      yield* _sources(field0.getChildren());
    } else {
      yield item;
    }
  }
}

List<MenuEntry> replaceSourceRows(LumitState app, LumitUiState ui) {
  final project = app.project;
  final comp = ui.selectedComp;
  if (project == null || comp == null) return const [];
  final targets = selectedEntries(ui).where(canReplaceSource).toList();
  if (targets.isEmpty) return const [];
  final revision = ui.model.revision;
  final current = targets.first.info.source;
  final names = <ItemReference, String>{};
  try {
    names.addAll({
      for (final (item, name) in comp.replacementSources(
          layers: [for (final e in targets) e.layer.internallayerId]))
        item: name,
    });
  } on BridgeError catch (error) {
    reportEditFailure(app, error);
    return const [];
  }

  List<MenuEntry> rows(List<ItemReference> items) {
    final out = <MenuEntry>[];
    for (final item in items) {
      final name = names[item];
      if (name == null) continue;
      if (item case ItemReference_Folder(:final field0)) {
        final inside = rows(field0.getChildren());
        if (inside.isNotEmpty) out.add(MenuEntry.submenu(name, inside));
      } else {
        out.add(MenuEntry(
          name,
          () => replaceLayerSources(app, comp, targets, item, revision),
          checked: current == item,
        ));
      }
    }
    return out;
  }

  return [
    ...rows(project.getItems()),
    MenuEntry.divider(),
    MenuEntry(
        l10n.replaceSourceChoose, () => _choose(app, comp, targets, revision)),
  ];
}

Future<void> _choose(LumitState app, CompositionReference comp,
    List<BridgeLayerEntry> targets, int? revision) async {
  final project = app.project;
  if (project == null) return;
  final picked = await pickFootage();
  if (picked.isEmpty || app.project != project) return;
  if (revision != null && comp.documentRevision() != revision) {
    app.postNotice(l10n.cutRefusedStale);
    return;
  }
  final before = _sources(project.getItems()).toSet();
  project.beginUndoGroup();
  try {
    if (!await app.importFootagePaths([picked.first]) ||
        app.project != project) {
      return;
    }
    final fresh = _sources(project.getItems())
        .where((i) => i is ItemReference_Footage && !before.contains(i))
        .firstOrNull;
    if (fresh != null) replaceLayerSources(app, comp, targets, fresh, null);
  } finally {
    project.endUndoGroup();
  }
}
