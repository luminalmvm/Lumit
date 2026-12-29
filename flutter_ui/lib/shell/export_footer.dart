part of 'export_dialog_frb.dart';

extension _ListFooter on _ExportDialogState {
  Widget _listFooter(LumitTheme t) {
    final session = widget.host!.exportSession;
    return Container(
      key: const ValueKey('export-footer'),
      decoration:
          BoxDecoration(border: Border(top: BorderSide(color: t.hairline))),
      padding: const EdgeInsets.fromLTRB(
          dialogPadding, dialogFooterPad, dialogPadding, dialogFooterPad),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(children: [
            Expanded(child: _folderList(t)),
            if (_computers.isNotEmpty) ...[
              const SizedBox(width: 6),
              Expanded(child: _computerList()),
            ],
          ]),
          if (_on.isNotEmpty) _landsRow(t),
          const SizedBox(height: 10),
          ListenableBuilder(
            listenable: Listenable.merge([session.rows, session.delivery]),
            builder: (context, _) => _ending(t, session),
          ),
        ],
      ),
    );
  }

  static String _place(String folder) {
    final parts =
        folder.split(RegExp(r'[/\\]')).where((p) => p.isNotEmpty).toList();
    return parts.length < 2
        ? folder
        : parts.sublist(parts.length - 2).join(' / ');
  }

  Widget _folderList(LumitTheme t) {
    final folder = widget.list!.folder;
    return Builder(
      builder: (context) => SizedBox(
        height: dialogControlHeight,
        child: LumitTooltip(
          message: folder.isEmpty ? l10n.exportNotChosen : folder,
          child: HouseButton(
            key: const ValueKey('export-folder'),
            dropdown: true,
            onPressed: () {
              final box = context.findRenderObject()! as RenderBox;
              showMenuAt<void>(
                context: context,
                position: box.localToGlobal(Offset(0, box.size.height + 2)),
                rows: (close) => _folders(() => close(null)),
              );
            },
            child: Row(children: [
              glyph.LumitIcon(LumitIcons.folder, size: 13, colour: t.textMuted),
              const SizedBox(width: 7),
              Expanded(
                child: Text(
                    folder.isEmpty ? l10n.exportNotChosen : _place(folder),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis),
              ),
              Caret(colour: t.textMuted),
            ]),
          ),
        ),
      ),
    );
  }

  List<Widget> _folders(VoidCallback close) {
    final list = widget.list!;
    final path = widget.project?.path();
    final cut = path?.lastIndexOf(RegExp(r'[/\\]')) ?? -1;
    final offered = {
      if (list.folder.isNotEmpty) list.folder,
      if (cut > 0) path!.substring(0, cut),
      exportDefaultFolder(exportDefaultsGet(), projectPath: path),
    }..remove('');
    return [
      for (final folder in offered)
        MenuRow(
          onPressed: () {
            close();
            list.moveTo(folder);
          },
          child: MenuLabel(_place(folder), ticked: folder == list.folder),
        ),
      if (offered.isNotEmpty) const MenuDivider(),
      MenuRow(
        key: const ValueKey('export-folder-browse'),
        onPressed: () {
          close();
          unawaited(_pickFolder());
        },
        child: MenuLabel(l10n.exportBrowseEllipsis),
      ),
      MenuRow(
        key: const ValueKey('export-folder-show'),
        enabled: list.folder.isNotEmpty,
        onPressed: () {
          close();
          revealInFolder(path: list.folder);
        },
        child: MenuLabel(l10n.projectShowInFolder,
            enabled: list.folder.isNotEmpty),
      ),
    ];
  }

  Future<bool> _pickFolder() async {
    final picker = widget.picker ?? pickFolder;
    final folder = await picker();
    if (folder == null || !mounted) return false;
    widget.list!.moveTo(folder);
    return true;
  }

  Widget _ending(LumitTheme t, ExportSession session) {
    final list = widget.list!;
    final rows = session.rows.value;
    final todo = list.todo(rows);
    HouseButton button(String id, String label, VoidCallback? press,
            {bool primary = false}) =>
        HouseButton(
          key: ValueKey<String>(id),
          primary: primary,
          padding: EdgeInsets.symmetric(horizontal: primary ? 16 : 12),
          onPressed: press,
          child: Text(label),
        );
    Widget line(String first, String second, List<Widget> actions,
            {bool wraps = false}) =>
        Row(children: [
          Expanded(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(first,
                    key: const ValueKey('export-summary'),
                    style: t.bodyStrong,
                    maxLines: wraps ? 3 : 1,
                    overflow: TextOverflow.ellipsis),
                if (second.isNotEmpty) ...[
                  const SizedBox(height: 2),
                  Text(second,
                      key: const ValueKey('export-summary-more'),
                      style: t.small.copyWith(color: t.textMuted),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis),
                ],
              ],
            ),
          ),
          for (final action in actions) ...[
            const SizedBox(width: 8),
            SizedBox(height: dialogFooterButton, child: action),
          ],
        ]);

    if (_waiting case final waiting?) {
      return line(waiting, '',
          [button('export-footage-cancel', l10n.cancel, _stopWaiting)],
          wraps: true);
    }
    final count = todo.fold(0, (sum, f) => sum + list.groupOf(f).countOf(f));
    if (todo.isNotEmpty) {
      final trouble = _refused ?? (_check.isNotEmpty ? _check : null);
      final actions = [
        if (_refusedForAddon)
          button(
              'export-open-addons',
              l10n.openAddons,
              () => unawaited(showSettingsWindowFrb(context,
                  initialPage: SettingsPage.addons)))
        else if (_on.isEmpty)
          button('export-add-to-queue', l10n.exportAddToQueue,
              _canQueue ? () => _press(start: false) : null),
        LumitTooltip(
          message: chordLabel('Mod+Enter'),
          child: button('export-start', l10n.exportAction,
              _canQueue ? () => _press(start: true) : null,
              primary: true),
        ),
      ];
      if (trouble ?? _remoteSummary case final words?) {
        return line(words, '', actions, wraps: true);
      }
      final bytes = list.sizeOf(todo) ?? 0;
      final size = fileSize(bytes);
      final seconds = todo.every((f) => f.seconds != null || f.bytes != null)
          ? todo.fold(0.0, (sum, f) => sum + (f.seconds ?? 0))
          : 0.0;
      final room = _remoteStays ? null : _found?.room;
      final files = l10n.templateRowsFiles(count);
      return line(
          bytes <= 0
              ? files
              : count > 1
                  ? l10n.exportFilesAbout(files, size)
                  : todo.first.under
                      ? l10n.exportUnder(size)
                      : l10n.exportAbout(size),
          [
            if (seconds > 0) _takes(seconds),
            if (room != null) l10n.exportFree(byteSize(room.toInt())),
          ].join(' \u00b7 '),
          actions);
    }
    return _sentEnding(session, rows, button, line);
  }

  Widget _sentEnding(
      ExportSession session,
      List<BridgeExportQueueItem> rows,
      HouseButton Function(String, String, VoidCallback?, {bool primary}) button,
      Widget Function(String, String, List<Widget>) line) {
    final list = widget.list!;
    final ids = list.files.expand((f) => f.jobs).toSet();
    final mine = rows.where((r) => ids.contains(r.id)).toList();
    final files = l10n.templateRowsFiles(list.count);
    final running = mine
        .where((r) => r.state is BridgeExportQueueState_Running)
        .firstOrNull;
    if (running != null && running.held) {
      return line(l10n.remotePaused, files, [
        button('export-resume', l10n.exportResume,
            () => session.toggle(running.id)),
      ]);
    }
    final waits =
        mine.where((r) => r.state is BridgeExportQueueState_Waiting).toList();
    if (running != null || waits.any((r) => r.armed)) {
      final left = session.delivery.left;
      final words =
          running != null ? l10n.exportingNotice : l10n.exportQueueWaiting;
      return line(left == null ? words : exportMinutesLeft(left), files,
          [button('export-start', words, null)]);
    }
    if (waits.isNotEmpty) {
      return line(l10n.exportQueueWaiting, files, [
        button('export-start-queue', l10n.exportQueueStartRun, () {
          exportQueueStart();
          statusLineExportStarted.value++;
          session.refresh();
        }, primary: true),
      ]);
    }
    final seconds = mine.fold(
        0,
        (sum, r) => switch (r.state) {
              BridgeExportQueueState_Done(:final seconds) => sum + seconds,
              _ => sum,
            });
    final bytes = mine.fold(
        0,
        (sum, r) => switch (r.state) {
              BridgeExportQueueState_Done(:final bytes) => sum + bytes,
              _ => sum,
            });
    return line(
        bytes > 0 ? l10n.exportFilesTotal(files, fileSize(bytes)) : files,
        l10n.exportedIn(exportTook(seconds)), [
      button('export-show', l10n.projectShowInFolder,
          () => revealInFolder(path: mine.first.path)),
      button('export-again', l10n.remoteExportAgain, () {
        list.files.forEach(list.touched);
        unawaited(_press(start: true));
      }),
    ]);
  }

  bool _exportKey(KeyEvent event) {
    final host = widget.host!;
    final keys = HardwareKeyboard.instance;
    if (event is! KeyDownEvent ||
        event.logicalKey != LogicalKeyboardKey.enter ||
        !keys.isControlPressed && !keys.isMetaPressed ||
        keys.isShiftPressed ||
        keys.isAltPressed ||
        lumitModalOpen ||
        host.activePanel != Panel.exportSettings &&
            host.workspace.activePreset != WorkspacePreset.export ||
        widget.list!.todo(host.exportSession.rows.value).isEmpty) {
      return false;
    }
    FocusManager.instance.primaryFocus?.unfocus();
    unawaited(Future(() => mounted ? _press(start: true) : null));
    return true;
  }

  Future<void> _press({required bool start}) async {
    final list = widget.list!;
    final session = widget.host!.exportSession;
    if (list.busy || !_canQueue) return;
    if (!_remoteStays && list.folder.isEmpty && !await _pickFolder()) return;
    if (!mounted) return;
    _change(() {
      _refused = null;
      _refusedForAddon = false;
    });
    final app = context.read<LumitState>();
    if (app.relinking && !await app.settleRelinks()) return;
    list.busy = true;
    final which = list.todo(session.rows.value);
    try {
      _jobs = await list.jobsFor(which);
    } catch (error) {
      list.busy = false;
      if (mounted) _change(() => _refused = '$error');
      return;
    }
    if (!mounted) {
      list.busy = false;
      return;
    }
    list.keepLast(which);
    for (final of in list.groups) {
      of.over ? session.over.add(of.comp) : session.over.remove(of.comp);
    }
    _nextJob(start);
  }

  void _nextJob(bool start) {
    final list = widget.list!;
    final session = widget.host!.exportSession;
    while (_jobs.isNotEmpty) {
      final job = _jobs.removeAt(0);
      final comp = job.group.comp;
      final here = _on.isEmpty || exportIsStems(job.spec.codec) ||
          exportIsCaptions(job.spec.codec);
      try {
        if (!here) {
          comp.remoteSend(
              computer: _on == '*' ? '' : _on,
              spec: job.spec,
              path: _remoteStays ? _ExportDialogState._leaf(job.path) : job.path,
              lands: _stays
                  ? BridgeRemoteLands.worker
                  : BridgeRemoteLands.sender);
          exportLastComputer = _on;
          continue;
        }
        if (_footage != _ExportDialogState._footageAsItIs &&
            comp.shareLacking().isNotEmpty) {
          return _queueWithFootage(job.path, start: start, job: job);
        }
        list.sent(job,
            comp.queueExport(spec: job.spec, path: job.path, start: start));
      } catch (error) {
        _jobs.clear();
        final addon = comp.addonNeeded();
        _change(() {
          _refusedForAddon = addon;
          _refused = !here
              ? l10n.remoteNoComputer
              : addon
                  ? l10n.exportAddonMissing
                  : '$error';
        });
      }
    }
    list
      ..busy = false
      ..changed();
    if (start || _on.isNotEmpty) statusLineExportStarted.value++;
    session.refresh();
    revealExportPanel(widget.host!, Panel.exportQueue);
  }
}
