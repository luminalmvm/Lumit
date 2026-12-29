import 'package:flutter/widgets.dart' show BuildContext;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/layer_edit.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';

import '../l10n/strings.dart';
import '../shell/lottie_import_frb.dart' show asOneImport, importLottieFrb;
import '../shell/menu_bar_frb.dart' show MenuEntry, PickListEntry;
import '../shell/menu_layer_frb.dart' show selectedEntries;
import '../state/file_dialogs.dart';
import '../state/layer_edits.dart';
import 'insert_footage.dart' show runInProject;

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

bool replaceLayerSources(LumitState app, CompositionReference? comp,
    List<BridgeLayerEntry> targets, ItemReference item, int? revision) {
  if (comp == null || targets.isEmpty) return false;
  if (targets.every((entry) => entry.info.source == item)) return false;
  final edited = editLayers(app, comp, targets.map((e) => e.layer),
      BridgeLayerEdit.replaceSource(item: item), revision);
  if (edited == null) return false;
  if (item is ItemReference_Solid &&
      targets.any((entry) =>
          entry.info.retime != null ||
          entry.info.clips.any((clip) => clip.retimed))) {
    app.postNotice(l10n.replaceSourceRetimeRemoved);
  }
  app.notifyDocumentChanged();
  return true;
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

List<MenuEntry> replaceSourceRows(
    BuildContext context, LumitState app, LumitUiState ui) {
  final project = app.project;
  final comp = ui.selectedComp;
  if (project == null || comp == null) return const [];
  final targets = selectedEntries(ui).where(canReplaceSource).toList();
  if (targets.isEmpty) return const [];
  final revision = ui.model.revision;
  try {
    final choices = project.sourceChoices(layers: [for (final e in targets) e.layer]);
    var at=0;
    List<MenuEntry> rows(int depth) {
      final out = <MenuEntry>[];
      while (at < choices.length && choices[at].depth==depth) {
        final choice=choices[at++];
        out.add(choice.item is ItemReference_Folder
            ? MenuEntry.submenu(choice.name,rows(depth+1))
            : MenuEntry(choice.name,()=>replaceLayerSources(app,comp,targets,choice.item,revision),checked:choice.current));
      }
      return out;
    }
    return [
      ...rows(0),
      MenuEntry.divider(),
      MenuEntry(l10n.replaceSourceChoose,()=>_choose(context,app,comp,targets,revision)),
    ];
  } on BridgeError catch (error) {
    reportEditFailure(app,error);
    return const [];
  }
}

Future<void> _choose(BuildContext context, LumitState app,
    CompositionReference comp, List<BridgeLayerEntry> targets,
    int? revision) async {
  final project = app.project;
  if (project == null) return;
  final picked = await pickFootage();
  if (picked.isEmpty || app.project != project || !context.mounted) return;
  if (revision != null && comp.documentRevision() != revision) {
    app.postNotice(l10n.cutRefusedStale);
    return;
  }
  final path = picked.first;
  final before = _sources(project.getItems()).toSet();
  await asOneImport(app, () async {
    final rest = await importLottieFrb(context, app, [path], front: false);
    if (rest.isNotEmpty && !await app.importFootagePaths(rest) ||
        app.project != project) {
      return false;
    }
    final fresh = _sources(project.getItems())
        .where((i) => !before.contains(i) && !i.isUsed())
        .firstOrNull;
    final source = fresh ??
        switch (runInProject(project, path)) {
          final run? => ItemReference.footage(run),
          null => null,
        };
    if (source != null) replaceLayerSources(app, comp, targets, source, null);
    return source != null;
  });
}
