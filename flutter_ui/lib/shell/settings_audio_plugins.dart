part of 'settings_window_frb.dart';

extension _AudioPluginSettings on _SettingsWindowState {
  Future<void> _readAudioPlugins() async {
    try {
      final plugins = await audioPluginPreferences();
      if (mounted && !_updatingPlugins && _pluginScan == null) {
        _updatePluginSettings(() => _audioPlugins = plugins);
      }
    } catch (error) {
      if (mounted) {
        context
            .read<LumitState>()
            .postNotice(l10n.audioPluginsReadFailed, error: true, cause: error);
      }
    }
  }

  Future<void> _scanAudioPlugins({String? module}) async {
    if (_pluginScan != null || _updatingPlugins) return;
    final scan = AudioPluginScan();
    final app = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    _updatePluginSettings(() {
      _pluginScan = scan;
      _pluginProgress = null;
    });
    final progress = RustStreamSink<BridgeScanProgress>();
    StreamSubscription<BridgeScanProgress>? subscription;
    try {
      final pending = effectSchema
          .scanned(() => scan.run(module: module, progress: progress));
      subscription = progress.stream.listen((step) {
        if (mounted) _updatePluginSettings(() => _pluginProgress = step);
      }, onError: (_) {});
      final plugins = await pending;
      if (mounted) _updatePluginSettings(() => _audioPlugins = plugins);
      _refreshAudioPlugins(app, ui);
    } catch (error) {
      if (mounted) app.postNotice(l10n.audioPluginsScanFailed, error: true, cause: error);
    } finally {
      await subscription?.cancel();
      if (mounted) {
        _updatePluginSettings(() {
          _pluginScan = null;
          _pluginProgress = null;
        });
      }
    }
  }

  void _refreshAudioPlugins(LumitState app, LumitUiState ui) {
    effectSchema.forget();
    if (!mounted) return;
    try {
      ui.selectedComp?.audioPrepare();
    } catch (_) {}
    ui.model.reread();
    app.notifyDocumentChanged();
  }

  Future<void> _changeAudioPluginFolder(String path,
      {required bool add}) async {
    if (_pluginScan != null || _updatingPlugins) return;
    final app = context.read<LumitState>();
    _updatePluginSettings(() => _updatingPlugins = true);
    try {
      final plugins = await setAudioPluginFolder(path: path, add: add);
      if (!mounted) return;
      _updatePluginSettings(() {
        _audioPlugins = plugins;
        _updatingPlugins = false;
      });
      await _scanAudioPlugins();
    } catch (error) {
      if (mounted) {
        _updatePluginSettings(() => _updatingPlugins = false);
        app.postNotice(l10n.audioPluginsFolderFailed, error: true, cause: error);
      }
    }
  }

  Future<void> _switchAudioPlugin(
      BridgeAudioPluginRow row, bool enabled) async {
    final effect = row.effect;
    if (effect == null || _pluginScan != null || _updatingPlugins) return;
    final app = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    _updatePluginSettings(() => _updatingPlugins = true);
    try {
      final plugins =
          await setAudioPluginEnabled(effect: effect, enabled: enabled);
      if (!mounted) return;
      _updatePluginSettings(() {
        _audioPlugins = plugins;
        _updatingPlugins = false;
      });
      if (enabled) {
        await _scanAudioPlugins();
      } else {
        _refreshAudioPlugins(app, ui);
      }
    } catch (error) {
      if (mounted) {
        _updatePluginSettings(() => _updatingPlugins = false);
        app.postNotice(l10n.audioPluginsFolderFailed, error: true, cause: error);
      }
    }
  }

  List<Widget> _audioPluginPage(LumitTheme t) {
    final data = _audioPlugins;
    final scan = _pluginScan;
    final step = _pluginProgress;
    final ready = data != null && scan == null && !_updatingPlugins;
    return _sections(t, [
      (
        l10n.audioPluginsScanFolders,
        [
          _row(
              t,
              l10n.audioPluginsStandardFolders,
              HouseButton(
                key: const ValueKey('settings-audio-plugins-rescan'),
                small: true,
                onPressed: scan != null
                    ? scan.cancel
                    : ready
                        ? _scanAudioPlugins
                        : null,
                child: Text(
                    scan != null ? l10n.cancel : l10n.audioPluginsRescan,
                    style: t.small),
              ),
              description: [
                if (scan != null)
                  step == null
                      ? l10n.audioPluginsScanning
                      : l10n.audioPluginsScanItem(
                          step.done + 1, step.total, step.bundle),
                ...?data?.standardFolders,
              ].join('\n')),
          for (final folder in data?.customFolders ?? const <String>[])
            _row(
                t,
                folder,
                HouseButton(
                  key: ValueKey('settings-audio-plugins-remove-$folder'),
                  small: true,
                  frameless: true,
                  onPressed: ready
                      ? () => _changeAudioPluginFolder(folder, add: false)
                      : null,
                  child: Text(l10n.settingsAddonsRemove, style: t.small),
                )),
          _row(
              t,
              l10n.audioPluginsAddFolder,
              HouseButton(
                key: const ValueKey('settings-audio-plugins-add-folder'),
                small: true,
                onPressed: ready
                    ? () async {
                        final folder = await pickFolder();
                        if (mounted && folder != null) {
                          await _changeAudioPluginFolder(folder, add: true);
                        }
                      }
                    : null,
                child: Text(l10n.chooseEllipsis, style: t.small),
              )),
        ]
      ),
      (
        l10n.audioPluginsInstalled,
        [
          if (data != null && data.plugins.isEmpty)
            _row(t, l10n.audioPluginsEmpty, const SizedBox.shrink()),
          for (final plugin in data?.plugins ?? const <BridgeAudioPluginRow>[])
            _row(
                t,
                plugin.name,
                plugin.effect == null
                    ? HouseButton(
                        small: true,
                        onPressed: ready
                            ? () => _scanAudioPlugins(module: plugin.module)
                            : null,
                        child: Text(l10n.audioPluginsRetry, style: t.small),
                      )
                    : IgnorePointer(
                        ignoring: !ready,
                        child: HouseToggle(
                          key: ValueKey(
                              'settings-audio-plugin-${plugin.effect}'),
                          value: plugin.enabled,
                          onChanged: (enabled) =>
                              _switchAudioPlugin(plugin, enabled),
                        ),
                      ),
                description: [
                  plugin.format,
                  if (plugin.vendor.isNotEmpty) plugin.vendor,
                  if (plugin.issue case final issue?) issue
                ].join(' · '),
                searchTerms: '${plugin.vendor} ${plugin.format}'),
        ]
      ),
    ]);
  }
}
