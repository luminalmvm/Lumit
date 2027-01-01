part of 'effects_presets_panel_frb.dart';

const double _tileGap = 8;

extension _TemplateShelf on _EffectsPresetsPanelFrbState {
  void _readTemplates(List<BridgeLibraryTemplate> templates) {
    _templates = templates;
  }

  /// Hear the tiles' keys: the arrows, `Enter` and `F2` on the keyboard,
  /// which every handler hears, and `Delete` through the shell's claim.
  void _bindTileKeys(LumitUiState ui) {
    _keysUi = ui;
    HardwareKeyboard.instance.addHandler(_tileKeys);
    _priorDelete = ui.deleteClaim;
    ui.deleteClaim = _tileDelete;
  }

  void _disposeTemplates() {
    HardwareKeyboard.instance.removeHandler(_tileKeys);
    final ui = _keysUi;
    if (ui != null && ui.deleteClaim == _tileDelete) {
      ui.deleteClaim = _priorDelete;
    }
  }

  Set<String> get _templateGroups => {
        for (final t in _templates)
          ..._EffectsPresetsPanelFrbState._withParents(t.group),
      };

  bool _isFavouriteTemplate(LumitUiState ui, BridgeLibraryTemplate t) =>
      ui.workspace.isFavouriteEffect(templateFavouriteKey(t));

  Future<void> _placeTile(
      LumitUiState ui, BridgeLibraryTemplate template) async {
    final app = Provider.of<LumitState>(context, listen: false);
    await placeTemplateAtPlayhead(app, ui, template.path);
    ui.workspace.usedPreset(templateFavouriteKey(template));
  }

  LibraryPreset? get _picked {
    for (final grid in _tileGrids) {
      for (final t in grid) {
        if (t.selectionKey == _pickedTile) return t;
      }
    }
    return null;
  }

  bool get _hasKeys {
    final ui = _keysUi;
    if (!mounted || ui == null || lumitModalOpen) return false;
    if (ui.activePanel != Panel.presets) return false;
    final focused = FocusManager.instance.primaryFocus?.context;
    return focused == null ||
        (focused.widget is! EditableText &&
            focused.findAncestorWidgetOfExactType<EditableText>() == null);
  }

  /// The picked tile, while Effects & presets has the keys and no field or
  /// window has them first.
  LibraryPreset? get _keyedTile => _hasKeys ? _picked : null;

  bool _onTileKey(KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) return false;
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isMetaPressed || keys.isAltPressed) {
      return false;
    }
    final ui = _keysUi;
    if (!_hasKeys || ui == null || ui.keymap.stops(event)) return false;
    final picked = _picked;
    final key = event.logicalKey;
    if (picked == null) {
      final first = _visible.firstOrNull;
      if (first == null ||
          (key != LogicalKeyboardKey.arrowLeft &&
              key != LogicalKeyboardKey.arrowRight &&
              key != LogicalKeyboardKey.arrowUp &&
              key != LogicalKeyboardKey.arrowDown)) {
        return false;
      }
      _pickTile(first, plain: true);
      return true;
    }
    if (key == LogicalKeyboardKey.enter ||
        key == LogicalKeyboardKey.numpadEnter) {
      if (event is KeyDownEvent &&
          _selected.length == 1 &&
          !keys.isShiftPressed) {
        applyLibraryPreset(
            Provider.of<LumitState>(context, listen: false), ui, picked);
      }
      return true;
    }
    if (key == LogicalKeyboardKey.f2) {
      if (event is KeyDownEvent &&
          _selected.length == 1 &&
          !keys.isShiftPressed) {
        _renameItem(ui, picked);
      }
      return true;
    }
    final (across, down) = switch (key) {
      LogicalKeyboardKey.arrowLeft => (-1, 0),
      LogicalKeyboardKey.arrowRight => (1, 0),
      LogicalKeyboardKey.arrowUp => (0, -1),
      LogicalKeyboardKey.arrowDown => (0, 1),
      _ => (0, 0),
    };
    if (across == 0 && down == 0) return false;
    final next = _tileStep(across, down);
    if (next != null) _pickTile(next);
    return true;
  }

  bool _deleteClaim() {
    final picked = _keyedTile;
    final ui = _keysUi;
    if (picked == null || ui == null) return _priorDelete?.call() ?? false;
    _deleteItems(ui, _batch);
    return true;
  }

  /// The tile [across] along or [down] rows from the picked one, through
  /// every grid drawn as if they were one. Null at an edge.
  LibraryPreset? _tileStep(int across, int down) {
    final at = <(int, int)>[];
    for (var g = 0; g < _tileGrids.length; g++) {
      for (var i = 0; i < _tileGrids[g].length; i++) {
        if (_tileGrids[g][i].selectionKey == _pickedTile) at.add((g, i));
      }
    }
    if (at.isEmpty) return null;
    final (g, i) = at.first;
    final grid = _tileGrids[g];
    if (across != 0) {
      final flat = [for (final x in _tileGrids) ...x];
      final here = flat.indexWhere((x) => x.selectionKey == _pickedTile);
      final to = here + across;
      return to < 0 || to >= flat.length ? null : flat[to];
    }
    final cols = _gridColumns[g] ?? 2;
    final column = i % cols;
    final to = i + down * cols;
    if (to >= 0 && to < grid.length) return grid[to];
    // Down from the last row of a grid with a gap under the pick lands on
    // its last tile.
    if (down > 0 && i ~/ cols < (grid.length - 1) ~/ cols) return grid.last;
    final other = g + down;
    if (other < 0 || other >= _tileGrids.length) return null;
    final next = _tileGrids[other];
    final otherCols = _gridColumns[other] ?? 2;
    final row = down > 0 ? 0 : (next.length - 1) ~/ otherCols;
    return next[math.min(row * otherCols + column, next.length - 1)];
  }

  void _tileMenu(Offset at, LumitUiState ui, LibraryPreset item) {
    final template = item.template!;
    final app = Provider.of<LumitState>(context, listen: false);
    final favourite = _isFavouriteTemplate(ui, template);
    final targets = selectedEffectTargets(ui, ui.selectedLayers.value);
    final target = targets.length == 1 ? targets.single : null;
    final canApply = target != null && target.acceptsGraph(ui);
    final forTitle = ui.workspace.titleTemplate == template.path;
    showMenuAt<void>(
      context: context,
      position: at,
      width: 220,
      rows: (close) {
        void run(void Function() act) {
          close(null);
          act();
        }

        return [
          MenuRow(
            key: const ValueKey('template-place'),
            onPressed: () => run(() => _placeTile(ui, template)),
            child: MenuLabel(l10n.templatePlace),
          ),
          if (template.pictureInput)
            MenuRow(
              enabled: canApply,
              onPressed: () => run(() async {
                if (canApply &&
                    await applyGraphDrop(
                        app,
                        ui,
                        target,
                        TemplateDragData(template.path, template.name,
                            pictureInput: true))) {
                  ui.workspace.usedPreset(templateFavouriteKey(template));
                }
              }),
              child: MenuLabel(l10n.presetApplyGraph, enabled: canApply),
            ),
          MenuRow(
            key: const ValueKey('template-favourite'),
            onPressed: () =>
                run(() => this._star(ui, templateFavouriteKey(template))),
            child: MenuLabel(l10n.tipFavourite, ticked: favourite),
          ),
          MenuRow(
            key: const ValueKey('template-for-title'),
            onPressed: () => run(() =>
                ui.workspace.setTitleTemplate(forTitle ? '' : template.path)),
            child: MenuLabel(l10n.templateUseForTitle, ticked: forTitle),
          ),
          MenuRow(
            key: const ValueKey('template-open'),
            onPressed: () => run(() => openTemplate(app, ui, template.path)),
            child: MenuLabel(l10n.templateOpen),
          ),
          const MenuDivider(),
          MenuRow(
            key: const ValueKey('template-rename'),
            onPressed: () => run(() => _renameTemplate(ui, template)),
            child: MenuLabel(l10n.renameEllipsis,
                action: 'item.rename'),
          ),
          _moveRow(ui, [item], () => close(null)),
          MenuRow(
            key: const ValueKey('template-export'),
            onPressed: () => run(() => _pack(ui, [item])),
            child: MenuLabel(l10n.presetBrowserPack),
          ),
          MenuRow(
            key: const ValueKey('template-reveal'),
            onPressed: () => run(() => revealInFolder(path: template.path)),
            child: MenuLabel(l10n.projectShowInFolder),
          ),
          const MenuDivider(),
          MenuRow(
            key: const ValueKey('template-delete'),
            onPressed: () => run(() => _deleteItems(ui, [item])),
            child: MenuLabel(l10n.delete,
                action: 'edit.delete.selection'),
          ),
        ];
      },
    );
  }

  /// A template's file moved: the pick and Insert title's choice follow it.
  void _moved(LumitUiState ui, String from, String to) {
    if (ui.workspace.titleTemplate == from) ui.workspace.setTitleTemplate(to);
    _retarget(from, to);
    ui.presetsChanged.value++;
  }

  Future<void> _renameTemplate(
      LumitUiState ui, BridgeLibraryTemplate template) async {
    final name = await askThemeName(context,
        title: l10n.rename, suggested: template.name, confirm: l10n.rename);
    if (name == null || name == template.name || !mounted) return;
    try {
      _moved(ui, template.path,
          await renameTemplate(path: template.path, name: name));
    } catch (error) {
      // A name already taken, or a file that has gone: nothing changes.
      if (mounted) {
        context.read<LumitState>()
            .postNotice(l10n.libraryNotRenamed(template.name), error: true, cause: error);
      }
      ui.presetsChanged.value++;
    }
  }
}

class _TemplateLabel extends StatelessWidget {
  final BridgeLibraryTemplate template;
  final bool picked;
  const _TemplateLabel(this.template, this.picked);
  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final missing = template.missingFonts.isNotEmpty;
    final seconds = template.seconds.round();
    final length =
        '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';
    return HoverFill(
        selected: picked,
        inset: true,
        child: SizedBox(
            height: 20,
            child: Row(
              children: [
                if (template.nodeGraph)
                  Padding(
                    padding: const EdgeInsetsDirectional.only(end: 5),
                    child: LumitTooltip(
                      message: template.pictureInput
                          ? l10n.presetApplyGraph
                          : l10n.workspaceNodes,
                      child: glyph.LumitIcon(LumitIcons.nodes,
                          size: 13, colour: t.textSecondary),
                    ),
                  ),
                Expanded(
                  child: Text(template.name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.body
                          .copyWith(color: picked ? t.textPrimary : null)),
                ),
                if (seconds > 0)
                  Padding(
                    padding: const EdgeInsetsDirectional.only(start: 4),
                    child: Text(length,
                        style: t.small.copyWith(color: t.textMuted)),
                  ),
                if (missing)
                  LumitTooltip(
                    message: l10n
                        .templateMissingFonts(template.missingFonts.join(', ')),
                    child: Padding(
                      padding: const EdgeInsetsDirectional.only(start: 4),
                      child: glyph.LumitIcon(LumitIcons.missing,
                          key: ValueKey<String>(
                              'template-missing-${template.path}'),
                          size: 12,
                          colour: t.warning),
                    ),
                  ),
              ],
            )));
  }
}
