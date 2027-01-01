part of 'project_panel_frb.dart';

Future<void> _assetJob(LumitState app, Future<int> Function(MediaLibrary) task,
    {String Function()? problem}) async {
  final lib = MediaLibrary.current;
  if (lib.busy) {
    app.postNotice(l10n.assetsBusy);
    return;
  }
  try {
    await lib.run(() async {
      await lib.ready;
      final added = await task(lib);
      if (!lib.cancelled && added > 0) app.postNotice(l10n.assetsSaved);
    });
  } catch (error) {
    app.postNotice(problem?.call() ?? l10n.assetsProblem, error: true, cause: error);
  }
}

Future<int> _keep(MediaLibrary lib, List<LibraryAsset> made) async {
  if (!lib.cancelled) return lib.add(made);
  await lib.discard(made);
  return 0;
}

bool _leavesLinks(
    LumitUiState ui, List<UuidValue> clips, List<UuidValue> layers) {
  final picked = {
    for (final entry in ui.model.layers)
      if (clips.isEmpty
          ? layers.contains(entry.layer.internallayerId)
          : entry.info.clips.any((c) => clips.contains(c.id)))
        entry.layer.internallayerId: entry.info,
  };
  return picked.values.any((info) => [info.parent, info.matte?.layer]
      .any((id) => id != null && !picked.containsKey(id)));
}

Future<LibraryAsset?> _package(
    MediaLibrary lib, String parent, CompositionReference comp, String name,
    {List<UuidValue> clips = const [],
    List<UuidValue> layers = const [],
    bool linked = true,
    bool copy = false}) async {
  final id = MediaLibrary.newId();
  final item = LibraryAsset(id, name, AssetKind.composition,
      parent: parent, path: 'edits/$id.lumt');
  final job = LibrarySave();
  final saved = await lib.save(job.cancel, () {
    final progress = RustStreamSink<double>();
    final saving = job.save(
        composition: comp,
        path: lib.resolve(item),
        name: name,
        clips: clips,
        layers: layers,
        linked: linked,
        copyMedia: copy,
        onProgress: progress);
    progress.stream
        .listen((value) => lib.progress.value = value, onError: (_) {});
    return saving;
  });
  if (saved == null) return null;
  return LibraryAsset(
      id, name, saved.nodeGraph ? AssetKind.graph : AssetKind.composition,
      parent: parent,
      path: item.path,
      seconds: saved.seconds,
      input: saved.pictureInput);
}

Future<({String name, bool copy})?> _askSelection(
    BuildContext context, String suggested, bool copy) async {
  final name = await askThemeName(
    context,
    title: l10n.assetsSaveTitle,
    suggested: suggested,
    label: l10n.name,
    belowField: StatefulBuilder(
      builder: (context, set) => HouseCheckbox(
        key: const ValueKey('save-selection-copy'),
        value: copy,
        label: l10n.assetsCopyFootage,
        onChanged: (on) => set(() => copy = on),
      ),
    ),
  );
  return name == null ? null : (name: name, copy: copy);
}

Future<void> _saveSelection(BuildContext context, String folder,
    {String? layer}) async {
  final ui = context.read<LumitUiState>();
  final app = context.read<LumitState>();
  final comp = ui.selectedComp;
  final clips = layer == null ? ui.selectedCutPlacements : <UuidValue>[];
  final layers = ui.selectedLayers.value.map((l) => l.internallayerId).toList();
  if (layer != null && !layers.any((l) => l.toString() == layer)) {
    layers
      ..clear()
      ..add(UuidValue.fromString(layer));
  }
  if (comp == null || clips.isEmpty && layers.isEmpty) return;
  final linked = ui.workspace.activePreset == WorkspacePreset.audio
      ? ui.audioLinked.value
      : ui.cutLinked.value;
  final workspace = ui.workspace;
  const preference = 'copy_selection_media';
  final previous = workspace.assetBrowser[preference] == true;
  final choice = await _askSelection(
      context, l10n.cutSelectionCompName(comp.getSettings().name), previous);
  if (choice == null || comp != ui.selectedComp) return;
  final (:name, :copy) = choice;
  await _assetJob(app, (lib) async {
    final saved = await _package(lib, folder, comp, name,
        clips: clips, layers: layers, linked: linked, copy: copy);
    if (saved == null) return 0;
    final added = await _keep(lib, [saved]);
    if (added > 0 && !lib.cancelled && copy != previous) {
      workspace.assetBrowser[preference] = copy;
      workspace.save();
    }
    return added;
  },
      problem: () => _leavesLinks(ui, clips, layers)
          ? l10n.assetsSelectionMissing
          : l10n.assetsProblem);
}

Future<void> _saveItems(
    LumitState app, List<ItemReference> items, String parent,
    {bool copy = false}) async {
  final project = app.project;
  if (project == null || items.isEmpty) return;
  await _assetJob(app, (lib) async {
    final entries = <LibraryAsset>[];
    final seen = <String>{};
    Future<void> one(ItemReference item, String dest) async {
      if (lib.cancelled || !seen.add(projectItemId(item))) return;
      if (project != app.project) throw StateError('project');
      final id = MediaLibrary.newId();
      final name = item.name();
      switch (item) {
        case ItemReference_Folder(:final field0):
          entries.add(LibraryAsset(id, name, AssetKind.folder, parent: dest));
          for (final child in field0.getChildren()) {
            await one(child, id);
          }
        case ItemReference_Footage(:final field0):
          final file = libraryPath(project, field0);
          final path = copy ? await lib.copy(file) : file;
          if (path != null) {
            entries.add(LibraryAsset(id, name, AssetKind.media,
                parent: dest, path: path));
          }
        case ItemReference_Composition(:final field0):
          final saved = await _package(lib, dest, field0, name, copy: copy);
          if (saved != null) entries.add(saved);
        case ItemReference_Solid(:final field0):
          final definition = field0.getDefinition();
          final stage = await presetStage();
          try {
            final project = stage.handle();
            final comp = project.newComposition(name: name);
            final layer = comp.addSolidLayer();
            layer.setSolidSettings(definition: definition, allLayers: true);
            final saved = await _package(lib, dest, comp, name,
                layers: [layer.internallayerId]);
            if (saved != null) entries.add(saved);
          } finally {
            stage.dispose();
          }
      }
    }

    try {
      for (final i in [...items]..sort((a, b) =>
          (a is ItemReference_Folder ? 0 : 1)
              .compareTo(b is ItemReference_Folder ? 0 : 1))) {
        await one(i, parent);
      }
    } catch (_) {
      await lib.discard(entries);
      rethrow;
    }
    return _keep(lib, entries);
  });
}

Future<void> _addPaths(LumitState app, List<String> paths, String dest,
    {bool copy = false}) async {
  if (paths.isEmpty) return;
  await _assetJob(app, (lib) async {
    final entries = <LibraryAsset>[];
    for (final path in paths) {
      if (lib.cancelled) return 0;
      final folder = await Directory(path).exists();
      final source = copy && !folder ? await lib.copy(path) : path;
      if (source != null) {
        entries.add(LibraryAsset(MediaLibrary.newId(), assetName(path),
            folder
                ? AssetKind.external
                : _extensionOf(path) == 'lumt'
                    ? AssetKind.composition
                    : AssetKind.media,
            parent: dest, path: source));
      }
    }
    return _keep(lib, entries);
  });
}

Future<void> _moveLibrary(
    LumitState app, Set<String> ids, String parent) async {
  try {
    await MediaLibrary.current.move(ids, parent);
  } catch (error) {
    app.postNotice(l10n.assetsProblem, error: true, cause: error);
  }
}

Widget _saveTarget(BuildContext context, String parent, Widget child,
    {VoidCallback? onSaved, bool moves = true}) {
  final app = context.read<LumitState>();
  Set<String>? own(Object? data) => switch (data) {
        _FolderMove(:final ids) || _LibraryTemplate(:final ids) => ids,
        LibraryDragData(:final ids) => ids.toSet(),
        _ => null,
      };
  bool wanted(Object? data) {
    final ids = own(data);
    if (ids == null) return droppedProjectItems(data)?.isNotEmpty == true;
    if (ids.isEmpty) return true;
    final entries = MediaLibrary.current.entries;
    for (var id = parent; id.isNotEmpty; id = entries[id]?.parent ?? '') {
      if (ids.contains(id)) return false;
    }
    return moves && ids.any((id) => entries[id]?.parent != parent);
  }

  return MetaData(
      metaData: LibraryReceiver(
          (layer) => _saveSelection(context, parent, layer: layer)),
      behavior: HitTestBehavior.translucent,
      child: DragTarget<Object>(
          onWillAcceptWithDetails: (d) => own(d.data) == null
              ? wanted(d.data)
              : onSaved == null,
          onAcceptWithDetails: (d) async {
            if (!wanted(d.data)) return;
            if (d.data
                case _LibraryTemplate(:final ids) || _FolderMove(:final ids)) {
              await _moveLibrary(app, ids, parent);
            } else if (d.data case LibraryDragData(:final ids, :final paths)) {
              if (ids.isNotEmpty) {
                await _moveLibrary(app, ids.toSet(), parent);
              } else {
                await _addPaths(app, paths, parent);
              }
            } else if (droppedProjectItems(d.data) case final items?) {
              await _saveItems(app, items, parent);
            }
            onSaved?.call();
          },
          builder: (context, over, _) =>
              _dropFrame(context, over.any(wanted), child)));
}

extension _AssetActions on _LibraryContentsState {
  Future<void> _addFiles(bool copy) async {
    final app = context.read<LumitState>();
    final dest = _destination;
    final files = await pickFootage();
    await _addPaths(app, files, dest, copy: copy);
  }

  Future<void> _connect() async {
    final app = context.read<LumitState>();
    final dest = _destination;
    final folder = await pickFolder();
    if (folder != null) await _addPaths(app, [folder], dest);
  }

  Future<void> _newFolder() async {
    final dest = _destination;
    final name =
        await askThemeName(context, title: l10n.assetsNew, suggested: '');
    if (name != null && name.trim().isNotEmpty) {
      await _change(() => lib.add([
            LibraryAsset(MediaLibrary.newId(), name.trim(), AssetKind.folder,
                parent: dest)
          ]));
    }
  }

  Future<void> _editName(LibraryAsset item, {bool tags = false}) async {
    final name = await askThemeName(context,
        title: tags ? l10n.assetsTags : l10n.assetsRename,
        suggested: tags ? item.tags : item.name);
    if (name != null && (tags || name.trim().isNotEmpty)) {
      await _change(() => lib.change((all) {
            if (tags) {
              all[item.id]?.tags = name.trim();
            } else {
              all[item.id]?.name = name.trim();
            }
          }));
    }
  }

  Future<void> _remove([Set<String>? chosen]) async {
    final ids = chosen ?? selected.toSet();
    final saved = lib.entries.values.any((e) =>
        e.packed && (ids.contains(e.id) || ids.any((id) => _under(e, id))));
    if (ids.isEmpty ||
        !await askBefore(
            context,
            saved ? l10n.assetsRemoveSavedAsk : l10n.assetsRemoveAsk,
            l10n.assetsRemove)) {
      return;
    }
    await _change(() => lib.remove(ids));
    _clear();
    if (_gone(b.folder)) {
      _enter('', 0);
    } else {
      _redraw();
    }
  }

  Future<void> _change(Future<void> Function() task) async {
    final app = context.read<LumitState>();
    try {
      await task();
    } catch (error) {
      app.postNotice(l10n.assetsProblem, error: true, cause: error);
    }
  }

  void _star(LibraryAsset item) => _change(() => lib.change((all) {
        all[item.id]?.favourite = !item.favourite;
      }));

  List<_Choice> get _addMenu {
    final ui = context.read<LumitUiState>();
    return [
      (l10n.assetsFiles, () => _addFiles(false), null),
      (l10n.assetsCopy, () => _addFiles(true), null),
      (l10n.assetsConnect, _connect, null),
      (l10n.assetsNew, _newFolder, null),
      (
        l10n.assetsLocation,
        () async {
          await _change(() async {
            await Directory(lib.root).create(recursive: true);
            revealInFolder(path: lib.root);
          });
        },
        null
      ),
      ('', null, null),
      (
        l10n.assetsSave,
        ui.selectedCutPlacements.isEmpty && ui.selectedLayers.value.isEmpty
            ? null
            : () => _saveSelection(context, _destination),
        null
      ),
    ];
  }

  Future<void> _use(LibraryAsset item,
      {bool place = false, bool projectOnly = false}) async {
    if (item.folder) {
      _enter(item.id, 0);
      return;
    }
    final app = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    final comp = ui.selectedComp;
    final project = app.project;
    final frame = ui.playheadFrame.value;
    final path = lib.resolve(item);
    if (!place && !projectOnly) {
      await ui.previewLibraryAsset(item.name, path, package: item.package);
      return;
    }
    final media = selected.contains(item.id) && item.kind == AssetKind.media
        ? _picked.where((e) => e.kind == AssetKind.media).toList()
        : [item];
    final files = media.map(lib.resolve).toList();
    try {
      if (!mayOpen(path: path) || !await File(path).exists()) {
        throw FileSystemException();
      }
      if (!mounted || app.project != project || ui.selectedComp != comp) return;
      if (item.package) {
        if (place) {
          await placeTemplateAtPlayhead(app, ui, path);
        } else {
          final opened = await bringTemplate(app, path);
          if (opened == null) return;
          app.notifyDocumentChanged();
          if (mounted) widget.added([ItemReference.composition(opened)]);
        }
      } else if (place && comp != null) {
        final source = ui.sourceView;
        if (files.length == 1 &&
            source != null &&
            source.library?.path == path &&
            (source.sourceIn != null || source.sourceOut != null)) {
          ui.placeSource(source, insert: true);
        } else {
          if (mounted) {
            await placeLibraryDrop(context, app, ui, comp,
                LibraryDragData(files, [], item.name), frame);
          }
        }
      } else {
        final imported = await addLibraryFiles(context, app, files);
        if (imported.isEmpty) return;
        if (mounted) widget.added(imported);
      }
      if (lib.entries.containsKey(item.id)) {
        await lib.used(media.map((e) => e.id));
      }
    } catch (error) {
      app.postNotice(l10n.assetsProblem, error: true, cause: error);
    }
  }

  Future<void> _locate(LibraryAsset e) async {
    final path =
        e.folder ? await pickFolder() : (await pickFootage()).firstOrNull;
    if (path != null) {
      await _change(() => lib.change((all) {
            all[e.id]?.path = path;
          }));
      if (mounted) _watch();
    }
  }

  Future<void> _replace(ItemReference_Footage target, LibraryAsset e) async {
    final app = context.read<LumitState>();
    final path = lib.resolve(e);
    final project = app.project;
    if (!await askBefore(
        context, '${target.name()}  →  ${e.name}', l10n.assetsChange)) {
      return;
    }
    if (!mounted || app.project != project) return;
    await _change(() async {
      if (!mayOpen(path: path) || !await File(path).exists()) {
        throw FileSystemException();
      }
      if (!mounted || app.project != project) return;
      await app.relink(target.field0, path);
      if (app.project != project) return;
      app.notifyDocumentChanged();
      if (mounted) bound.model.refresh();
    });
  }

  void _menu(LibraryAsset e, Offset at, {bool only = false}) {
    final saved = lib.entries.containsKey(e.id);
    final next = !e.favourite;
    final items = only ? [e] : _picked.toList();
    final ids = only ? {e.id} : selected.toSet();
    final target = context.read<LumitUiState>().selectedProjectItem.value;
    _options(context, at, [
      if (items.length == 1)
        (e.folder ? l10n.assetsOpen : l10n.assetsPreview, () => _use(e), null),
      if (e.folder && saved && items.length == 1)
        (
          widget.owner._pinLabel(b, e.id),
          () => widget.owner._pin(b, e.id),
          null
        ),
      if (e.path.isNotEmpty)
        (
          l10n.projectShowInFolder,
          () => revealInFolder(path: lib.resolve(e)),
          null
        ),
      if (e.kind == AssetKind.media &&
          items.length == 1 &&
          target is ItemReference_Footage)
        (l10n.assetsChange, () => _replace(target, e), null),
      if (!e.folder && canUse) ...[
        if (items.any((a) => lib.marks.containsKey(lib.resolve(a))))
          (
            l10n.assetsClearRange,
            () {
              for (final a in items) {
                lib.mark(lib.resolve(a), null);
              }
            },
            null
          ),
        (l10n.assetsImport, () => _use(e, projectOnly: true), null),
        (l10n.assetsPlace, !canPlace ? null : () => _use(e, place: true), null),
      ],
      if (!saved)
        (
          l10n.assetsAdd,
          () => _addPaths(
              context.read<LumitState>(), items.map(lib.resolve).toList(), ''),
          null
        ),
      if (saved && ids.every(lib.entries.containsKey)) ...[
        ('', null, null),
        (
          e.favourite ? l10n.assetsUnstar : l10n.assetsStar,
          () => _change(() => lib.change((all) {
                for (final id in ids) {
                  all[id]?.favourite = next;
                }
              })),
          null
        ),
        if (items.length == 1) ...[
          (l10n.assetsRename, () => _editName(e), null),
          (l10n.assetsTags, () => _editName(e, tags: true), null),
          if (!e.managed && e.path.isNotEmpty)
            (l10n.assetsLocate, () => _locate(e), null),
          if (e.kind == AssetKind.media && positions.containsKey(e.id))
            (
              l10n.assetsPoster,
              () => _change(() => lib.change((a) {
                    a[e.id]?.poster = positions[e.id]!;
                  })),
              null
            ),
          if (e.poster != 0)
            (
              l10n.assetsResetPoster,
              () => _change(() => lib.change((a) {
                    a[e.id]?.poster = 0;
                  })),
              null
            ),
        ],
        if (items.every((a) => a.kind == AssetKind.media && !a.managed))
          (
            l10n.assetsCopy,
            () => _assetJob(context.read<LumitState>(), (catalog) async {
                  final changes = <String, String>{};
                  for (final asset in items) {
                    final file = await catalog.copy(asset.path);
                    if (file == null) return 0;
                    changes[asset.id] = file;
                  }
                  await catalog.change((all) {
                    for (final e in changes.entries) {
                      all[e.key]?.path = e.value;
                    }
                  });
                  return changes.length;
                }),
            null
          ),
        (
          l10n.assetsMove,
          () => _options(context, at, [
                for (final (id, title) in _folders)
                  if (!ids.contains(id) &&
                      !items.any((a) =>
                          id.isNotEmpty && _under(lib.entries[id]!, a.id)) &&
                      items.any((a) => a.parent != id) &&
                      (id.isEmpty || lib.entries[id]?.kind == AssetKind.folder))
                    (title, () => _change(() => lib.move(ids, id)), null)
              ]),
          null
        ),
        ('', null, null),
        (
          e.kind == AssetKind.external
              ? l10n.assetsDisconnect
              : l10n.assetsRemove,
          () => _remove(ids),
          null
        ),
      ]
    ]);
  }
}
