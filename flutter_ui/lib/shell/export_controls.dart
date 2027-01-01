import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../main.dart';
import '../panels/timeline_extras_frb.dart' show showMenuAt;
import '../src/rust/api/export.dart';
import '../src/rust/api/export/session.dart';
import '../src/rust/api/shell.dart' show revealInFolder;
import '../state/dock.dart';
import '../state/export_delivery.dart';
import '../state/export_plan.dart' show exportHalted;
import '../state/export_session.dart';
import '../state/external_links.dart';
import '../state/media_library.dart' show assetName;
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'export_queue_frb.dart' show clockTime, fileSize;
import 'export_queue_rows.dart'
    show exportErrorWords, exportFailedWord, exportHaltedWhy;

class PausedExportButton extends StatelessWidget {
  const PausedExportButton({super.key, required this.folded});
  final bool folded;

  @override
  Widget build(BuildContext context) {
    final ui = context.read<LumitUiState>();
    final session = ui.exportSession;
    return ListenableBuilder(
        listenable: Listenable.merge([ui.workspace, session.delivery]),
        builder: (context, _) {
          if (!session.delivery.paused ||
              ui.workspace.activePreset == WorkspacePreset.export) {
            return const SizedBox.shrink();
          }
          final t = ThemeScope.of(context).theme;
          return LumitTooltip(
              message: l10n.exportPausedBadge,
              child: HouseButton(
                small: true,
                onPressed: () {
                  openExportPage(context: context);
                  session.showSource();
                },
                child: Row(mainAxisSize: MainAxisSize.min, children: [
                  glyph.LumitIcon(LumitIcons.pause,
                      size: 13,
                      colour: t.textPrimary,
                      semanticLabel: l10n.exportPausedBadge),
                  if (!folded) ...[
                    const SizedBox(width: 5),
                    Text(l10n.exportPausedBadge)
                  ],
                ]),
              ));
        });
  }
}

class ExportControls extends StatelessWidget {
  const ExportControls({super.key});

  @override
  Widget build(BuildContext context) {
    final ui = context.read<LumitUiState>();
    final session = ui.exportSession;
    final motion = ThemeScope.of(context).motion.makeRoom;
    return ListenableBuilder(
        listenable: ui.workspace,
        builder: (context, _) {
          if (ui.workspace.activePreset != WorkspacePreset.export || kIsWeb) {
            return const SizedBox.shrink();
          }
          return ListenableBuilder(
              listenable: session.delivery,
              builder: (context, _) {
                final d = session.delivery;
                final running = d.active;
                final t = ThemeScope.of(context).theme;
                final strip = running == null && d.finished.isEmpty
                    ? const SizedBox.shrink()
                    : SingleChildScrollView(
                        child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            mainAxisSize: MainAxisSize.min,
                            children: [
                            if (running != null)
                              HouseProgressBar(
                                  key: ValueKey(running.id),
                                  fraction: d.fraction,
                                  height: 3,
                                  sheen: !d.paused),
                            Padding(
                                padding: const EdgeInsets.symmetric(
                                    horizontal: 10, vertical: 7),
                                child: running != null
                                    ? _live(context, t, session, running)
                                    : _finished(context, t, d)),
                          ]));
                return motion.isStill
                    ? strip
                    : AnimatedSize(
                        duration: motion.duration,
                        curve: motion.curve,
                        alignment: Alignment.bottomCenter,
                        child: strip,
                      );
              });
        });
  }

  String _stage(ExportDelivery d) {
    if (d.paused) return l10n.remotePaused;
    return switch (d.phase) {
      BridgeExportPhase.preparing => l10n.exportPreparing,
      BridgeExportPhase.checking => l10n.exportChecking,
      BridgeExportPhase.reusing => l10n.exportReusing,
      BridgeExportPhase.mixing => l10n.exportMixing,
      BridgeExportPhase.exporting => l10n.exportingNotice,
      BridgeExportPhase.finalising => l10n.exportFinalising,
    };
  }

  Widget _layout(Widget info, List<Widget> buttons) =>
      LayoutBuilder(builder: (context, box) {
        final actions = Wrap(
            spacing: 6,
            runSpacing: 4,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: buttons);
        if (box.maxWidth < 710) {
          return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [info, const SizedBox(height: 6), actions]);
        }
        return Row(children: [
          Expanded(child: info),
          const SizedBox(width: 10),
          ConstrainedBox(
              constraints: BoxConstraints(maxWidth: box.maxWidth * 0.43),
              child: actions)
        ]);
      });

  Widget _live(BuildContext context, LumitTheme t, ExportSession session,
      BridgeExportQueueItem item) {
    final d = session.delivery;
    final info = item.activity;
    final fps = info != null && info.rate > 0 ? info.rate : item.fps;
    String tc(int frame) => timecodeOfRate(frame, (fps * 1000).round(), 1000);
    final speed = d.speed;
    final label = !d.paused
        ? l10n.remotePause
        : !d.canRevise
            ? l10n.exportResumeOriginal
            : d.edited
                ? l10n.exportResumeEdits
                : l10n.exportResume;
    final status = [
      _stage(d),
      if (!d.paused &&
          info?.mixing == true &&
          (d.phase == BridgeExportPhase.reusing ||
              d.phase == BridgeExportPhase.exporting))
        l10n.exportMixing,
      if (d.count > 1) l10n.exportQueueRunDone(d.position, d.count),
    ].join(' \u00b7 ');
    final metrics = [
      if (d.total > 0 && fps > 0) '${tc(d.written)} / ${tc(d.total)}',
      if (speed != null) l10n.exportSpeed(speed.toStringAsFixed(1)),
      l10n.exportElapsedTime(clockTime(d.elapsed)),
      if (speed != null && d.written < d.total)
        l10n.exportRemainingTime(
            clockTime(((d.total - d.written) / speed).ceil())),
      if (info != null &&
          info.kept > 0 &&
          fps > 0 &&
          d.phase != BridgeExportPhase.checking)
        l10n.exportKept(tc(info.kept)),
    ];
    return _layout(
        Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(children: [
                Flexible(
                    child: HouseButton(
                        small: true,
                        frameless: true,
                        padding: EdgeInsets.zero,
                        onPressed: session.showSource,
                        child: Text(item.compName,
                            maxLines: 1, overflow: TextOverflow.ellipsis))),
                const SizedBox(width: 8),
                Flexible(
                    flex: 2,
                    child: Text(status,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: t.body.copyWith(color: t.textSecondary))),
                if (d.total > 0) ...[
                  const SizedBox(width: 8),
                  Text('${(d.fraction * 100).toStringAsFixed(1)}%',
                      style: t.mono)
                ],
              ]),
              Wrap(spacing: 12, children: [
                for (final s in metrics)
                  Text(s, style: t.small.copyWith(color: t.textSecondary))
              ]),
            ]),
        [
          LumitTooltip(
              message: d.canRevise || d.paused
                  ? label
                  : l10n.exportPauseOriginalOnly,
              child: HouseButton(
                  primary: true,
                  onPressed:
                      d.phase == BridgeExportPhase.finalising && !d.paused
                          ? null
                          : () => session.toggle(item.id),
                  child: Row(mainAxisSize: MainAxisSize.min, children: [
                    glyph.LumitIcon(
                        d.paused ? LumitIcons.play : LumitIcons.pause,
                        size: 13,
                        semanticLabel: label),
                    const SizedBox(width: 6),
                    Flexible(
                        child: Text(label, overflow: TextOverflow.ellipsis)),
                  ]))),
          if (d.paused && d.canRevise)
            Builder(
                builder: (ctx) => LumitTooltip(
                    message: l10n.exportMoreOptions,
                    child: HouseButton(
                        onPressed: () {
                          final box = ctx.findRenderObject() as RenderBox;
                          showMenuAt<void>(
                              context: ctx,
                              position:
                                  box.localToGlobal(Offset(0, box.size.height)),
                              rows: (close) => [
                                    MenuRow(
                                        onPressed: () {
                                          close(null);
                                          session.toggle(item.id,
                                              original: true);
                                        },
                                        child: MenuLabel(
                                            l10n.exportResumeOriginal)),
                                    MenuRow(
                                        onPressed: () {
                                          close(null);
                                          session.toggle(item.id,
                                              restart: true);
                                        },
                                        child: MenuLabel(l10n.exportRestart)),
                                  ]);
                        },
                        child: glyph.LumitIcon(LumitIcons.more,
                            colour: t.textPrimary,
                            size: 14,
                            semanticLabel: l10n.exportMoreOptions)))),
          HouseButton(
              frameless: true,
              onPressed: () => session.cancel(item.id),
              child: Text(l10n.exportCancel)),
        ]);
  }

  Widget _finished(BuildContext context, LumitTheme t, ExportDelivery d) {
    final items = d.finished;
    final done =
        items.where((i) => i.state is BridgeExportQueueState_Done).toList();
    final failed = items.length - done.length;
    final last = failed == 0
        ? done.last
        : items.firstWhere((i) => i.state is BridgeExportQueueState_Failed);
    final halted = exportHalted(last);
    final states = done.map((i) => i.state as BridgeExportQueueState_Done);
    final bytes = states.fold(0, (sum, item) => sum + item.bytes);
    final time = states.fold(0, (sum, item) => sum + item.seconds);
    final summary = [
      if (items.length > 1) l10n.exportQueueRunDone(done.length, items.length),
      if (failed > (halted || items.length == 1 ? 1 : 0))
        l10n.exportQueueRunFailed(failed),
      if (time > 0) clockTime(time),
      if (bytes > 0) fileSize(bytes),
    ].join(' \u00b7 ');
    final detail = failed == 0
        ? last.path
        : halted
        ? exportHaltedWhy(last)
        : exportErrorWords((last.state as BridgeExportQueueState_Failed).error);
    return _layout(
        Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                  [
                    failed == 0
                        ? l10n.exportComplete
                        : halted || items.length == 1
                        ? exportFailedWord(last)
                        : l10n.exportQueueFailed,
                    if (summary.isNotEmpty) summary
                  ].join('   '),
                  style: t.body.copyWith(
                      color: failed == 0 ? t.textPrimary : t.warning)),
              LumitTooltip(
                  message: detail,
                  child: Text(detail,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.small.copyWith(color: t.textSecondary))),
            ]),
        [
          if (failed == 0 && canOpenExport(last.path))
            HouseButton(
                onPressed: () async {
                  if (!await openExportFile(last.path) && context.mounted) {
                    context
                        .read<LumitState>()
                        .postNotice(l10n.couldNotOpen(assetName(last.path)), error: true);
                  }
                },
                child: Text(l10n.exportOpenFile)),
          if (failed == 0 || last.partly != null)
            HouseButton(
                onPressed: () =>
                    revealInFolder(path: last.partly?.finished.last ?? last.path),
                child: Text(l10n.projectShowInFolder)),
          HouseButton(
              frameless: true,
              onPressed: d.dismiss,
              child: Text(l10n.exportDismiss)),
        ]);
  }
}
