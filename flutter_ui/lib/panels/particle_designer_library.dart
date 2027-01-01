part of 'particle_designer.dart';

enum _Scope { effect, system, tab }

const double _shelfTile = 96;

extension _Library on _ParticleDesignerState {
  Future<void> _readLibrary() async {
    final presets = await particleLibrary();
    if (mounted) _redraw(() => _presets = presets);
  }

  ui.Image? _pictureOf(BridgeParticlePreset preset) {
    final file = preset.picture;
    if (file == null) return null;
    if (_pictures.containsKey(preset.path)) return _pictures[preset.path];
    _pictures[preset.path] = null;
    () async {
      try {
        final codec = await ui.instantiateImageCodec(
            await File(file).readAsBytes(),
            targetWidth: (_shelfTile * 2).round());
        final frame = await codec.getNextFrame();
        codec.dispose();
        if (!mounted || !_pictures.containsKey(preset.path)) {
          frame.image.dispose();
          return;
        }
        _redraw(() => _pictures[preset.path] = frame.image);
      } catch (_) {}
    }();
    return null;
  }

  Future<void> _applyPreset(BridgeParticlePreset preset, _Scope scope) async {
    final String text;
    try {
      text = await readEffectPreset(path: preset.path);
    } catch (_) {
      return _unreadable();
    }
    if (mounted) _applyText(text, scope);
  }

  void _unreadable() {
    if (!mounted) return;
    Provider.of<LumitState>(context, listen: false)
        .postNotice(l10n.keymapFileUnreadable, error: true);
  }

  void _applyText(String text, _Scope scope) {
    final List<BridgeEffectInstance> fresh;
    try {
      fresh = widget.layer.particlePresetSystems(text: text, atFrame: _start);
    } catch (_) {
      return _unreadable();
    }
    if (fresh.isEmpty) return _unreadable();
    final first = {for (final v in fresh.first.getInfo().values) v.id: v.value};
    _closeTiles();
    switch (scope) {
      case _Scope.effect:
        _structural(() {
          for (final s in _systems.skip(1)) {
            widget.layer.removeSystem(effect: s.id);
          }
          if (fresh.length < 2) return;
          if (fresh.skip(1).every((s) => s.getInfo().partOf != null)) {
            widget.layer.applySavedPreset(
                effect: widget.layer
                    .getEffects()
                    .firstWhere((h) => h.id() == _head),
                text: text,
                atFrame: _start);
            return;
          }
          widget.layer.addSystems(head: _head, text: text, atFrame: _start);
          for (final h in widget.layer.getEffects()) {
            if (h.getInfo().partOf != _head) continue;
            widget.layer.removeSystem(effect: h.id());
            return;
          }
        });
        _redraw(() {
          _system = _head;
          _copyInto(_head, first, null);
        });
        _changed();
        _commit();
        _standOnEmitter();
      case _Scope.system:
        _edit(() => _copyInto(_system, first, null));
      case _Scope.tab:
        _edit(() => _copyInto(_system, first, _tabRows(_tab)));
    }
  }

  void _copyInto(
      UuidValue to, Map<String, BridgeEffectValue> from, Set<String>? rows) {
    final member = to != _head;
    for (final e in from.entries) {
      if (rows != null && !rows.contains(e.key)) continue;
      final shared = particulateShared.contains(e.key);
      final home = member && shared ? (rows == null ? null : _head) : to;
      if (home != null) _values[home]?[e.key] = e.value;
    }
  }

  bool _writePreset(String path, String name) {
    _commit();
    try {
      writeWhole(File(path), widget.layer.savePresetParts(
        name: name,
        effects: [for (final s in _systems) s.id],
        transformKeys: false,
        textAnimators: false,
      ));
      return true;
    } catch (error) {
      Provider.of<LumitState>(context, listen: false)
          .postNotice(l10n.particleSaveFailed, error: true, cause: error);
      return false;
    }
  }

  String get _suggested => _systems.firstOrNull?.customName ?? '';

  Future<void> _save() async {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final name = await askPresetName(context, ui.workspace, _suggested);
    if (name == null || name.trim().isEmpty || !mounted) return;
    final path = await presetPathFor(context, name.trim());
    if (path == null || !mounted || !_writePreset(path, name.trim())) return;
    if (_still case final still?) {
      try {
        await setPresetPicture(path: path, still: still);
      } catch (_) {}
    }
    ui.presetsChanged.value++;
    if (!mounted) return;
    _redraw(() => _pictures.remove(path)?.dispose());
    await _readLibrary();
  }

  Future<void> _export() async {
    final suggested = _suggested.isEmpty ? 'particles' : _suggested;
    final path = await pickPresetSaveLocation('$suggested.lumfx');
    if (path == null || !mounted) return;
    final name = path.split(RegExp(r'[/\\]')).last.replaceAll('.lumfx', '');
    _writePreset(path, name);
  }

  Future<void> _import() async {
    final path = await pickPresetToOpen();
    if (path == null || !mounted) return;
    final String text;
    try {
      text = await readEffectPreset(path: path);
    } catch (_) {
      return _unreadable();
    }
    if (mounted) _applyText(text, _Scope.effect);
  }

  void _presetMenu(Offset at, BridgeParticlePreset preset) {
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) => [
        for (final (scope, label, key) in [
          (_Scope.effect, l10n.particleApplyEffect, 'effect'),
          (_Scope.system, l10n.particleApplySystem, 'system'),
          (_Scope.tab, l10n.particleApplyTab, 'tab'),
        ])
          MenuRow(
            key: ValueKey<String>('particle-designer-apply-$key'),
            onPressed: () {
              close(null);
              unawaited(_applyPreset(preset, scope));
            },
            child: Text(label),
          ),
      ],
    );
  }

  Widget _tile(LumitTheme t, BridgeParticlePreset preset) => HoverMark(
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>('particle-designer-preset-${preset.path}'),
          behavior: HitTestBehavior.opaque,
          onTap: () => unawaited(_applyPreset(preset, _Scope.effect)),
          onSecondaryTapDown: (d) => _presetMenu(d.globalPosition, preset),
          child: SizedBox(
            width: _shelfTile,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Container(
                  height: _shelfTile * 9 / 16,
                  decoration: BoxDecoration(
                    color: t.surface0,
                    borderRadius: BorderRadius.circular(t.tokens.rSm),
                    border: Border.all(
                        color: Color.lerp(t.hairline, t.hairlineStrong, lit)!),
                  ),
                  clipBehavior: Clip.antiAlias,
                  child: RawImage(image: _pictureOf(preset), fit: BoxFit.cover),
                ),
                const SizedBox(height: 3),
                Text(preset.name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.small.copyWith(
                        color:
                            Color.lerp(t.textSecondary, t.textPrimary, lit))),
              ],
            ),
          ),
        ),
      );

  Widget _libraryPane(LumitTheme t) {
    final shelves = <String, List<BridgeParticlePreset>>{};
    for (final p in _presets) {
      (shelves[p.group] ??= []).add(p);
    }
    Widget grid(List<BridgeParticlePreset> presets) => Padding(
          padding: const EdgeInsets.only(top: 4),
          child: Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [for (final p in presets) _tile(t, p)],
          ),
        );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(dialogPadding, 8, 8, 4),
          child: Text(t.kickerCase(l10n.particleLibrary), style: t.kicker),
        ),
        Expanded(
          child: ListView(
            key: const ValueKey('particle-designer-library'),
            padding: const EdgeInsets.only(bottom: 8),
            children: [
              for (final MapEntry(key: group, value: presets)
                  in shelves.entries)
                if (group.isEmpty)
                  Padding(
                    padding:
                        const EdgeInsets.symmetric(horizontal: dialogPadding),
                    child: grid(presets),
                  )
                else
                  dialogFold(
                    t,
                    key: ValueKey<String>('particle-designer-shelf-$group'),
                    title: group.substring(group.lastIndexOf('/') + 1),
                    open: _openShelves.contains(group),
                    onToggle: () => _redraw(() {
                      if (!_openShelves.remove(group)) _openShelves.add(group);
                    }),
                    readingAt: _leftWidth - dialogPadding * 2,
                    rows: [grid(presets)],
                  ),
            ],
          ),
        ),
      ],
    );
  }
}
