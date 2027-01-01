import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/otio.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/app_state.dart';
import '../state/dock.dart';
import '../state/file_dialogs.dart';
import '../state/media_library.dart' show assetName;
import '../state/ui_state.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';

Future<void> importOtioFrb(BuildContext context, LumitState app) async {
  final project = app.project;
  final ui = context.read<LumitUiState>();
  if (project == null) return;
  final path = await pickOtioToOpen();
  if (path == null || !context.mounted || app.project != project) return;
  final transfer = OtioTransfer();
  try {
    final result = await app.withBusyCard(
      l10n.otioImporting,
      (progress) => transfer.readTimeline(
          project: project, path: path, onProgress: progress),
      cancel: transfer.cancel,
      after: const Duration(milliseconds: 150),
    );
    if (result == null || !context.mounted || app.project != project) return;
    if (ui.workspace.activePreset != WorkspacePreset.cut) {
      ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    }
    ui.setSelectedComp(result.composition);
    app.notifyDocumentChanged();
    await _report(context, result.issues);
    await app.offerConnections();
  } catch (error) {
    app.postNotice(l10n.importFailed(assetName(path)), error: true, cause: error);
  }
}

Future<void> exportOtioFrb(
    BuildContext context, LumitState app, CompositionReference comp) async {
  final project = app.project;
  final transfer = OtioTransfer();
  var file = '';
  try {
    final name = file = comp.getSettings().name;
    final prepared = await app.withBusyCard(
      l10n.otioChecking,
      (progress) =>
          transfer.prepareTimeline(composition: comp, onProgress: progress),
      cancel: transfer.cancel,
      after: const Duration(milliseconds: 150),
    );
    if (prepared == null || !context.mounted || app.project != project) return;
    if (!await _report(context, prepared.issues, exporting: true) ||
        !context.mounted ||
        app.project != project) {
      return;
    }
    final path = await pickExportSaveLocation(
      '$name.otio',
      extension: 'otio',
      label: l10n.otioFileType,
    );
    if (path == null || !context.mounted || app.project != project) return;
    file = assetName(path);
    final written = await app.withBusyCard(
      l10n.otioExporting,
      (progress) => transfer.writeTimeline(
          timeline: prepared.timeline, path: path, onProgress: progress),
      cancel: transfer.cancel,
      after: const Duration(milliseconds: 150),
    );
    if (written == true && context.mounted) app.postNotice(l10n.otioExported);
  } catch (error) {
    app.postNotice(l10n.exportFailed(file), error: true, cause: error);
  }
}

Future<bool> _report(BuildContext context, List<BridgeOtioIssue> issues,
    {bool exporting = false}) async {
  if (issues.isEmpty) return true;
  return await showLumitModal<bool>(
        context: context,
        id: 'otio-report',
        initialSize: Size(
            520, (110.0 + issues.length * 38).clamp(240.0, 480.0).toDouble()),
        builder: (close) => Builder(builder: (context) {
          final t = ThemeScope.of(context).theme;
          return DialogFrame(children: [
            dialogTitleBar(t,
                title: exporting ? l10n.otioExportReport : l10n.otioReport,
                keyPrefix: 'otio-report',
                onClose: () => close(null)),
            Expanded(
              child: ListView.separated(
                padding: dialogBodyPadding,
                itemCount: issues.length,
                separatorBuilder: (_, index) => const SizedBox(height: 8),
                itemBuilder: (_, index) {
                  final issue = issues[index];
                  final message = switch (issue.kind) {
                    BridgeOtioIssueKind.media =>
                      l10n.otioMissingMedia(issue.name),
                    BridgeOtioIssueKind.feature =>
                      l10n.otioUnsupportedFeature(issue.name),
                    BridgeOtioIssueKind.transition =>
                      l10n.otioAdjustedTransition(issue.name),
                    BridgeOtioIssueKind.settings => l10n.otioDefaultSize,
                    BridgeOtioIssueKind.picture => l10n.otioPicture(issue.name),
                    BridgeOtioIssueKind.mix => l10n.otioMix(issue.name),
                    BridgeOtioIssueKind.retime => l10n.otioRetime(issue.name),
                    BridgeOtioIssueKind.placeholder =>
                      l10n.otioPlaceholder(issue.name),
                    BridgeOtioIssueKind.omitted => l10n.otioOmitted(issue.name),
                  };
                  return Text(message, style: t.body);
                },
              ),
            ),
            dialogFooter(t, keyPrefix: 'otio-report', actions: [
              if (exporting)
                HouseButton(
                    onPressed: () => close(false), child: Text(l10n.cancel)),
              HouseButton(
                  primary: true,
                  onPressed: () => close(true),
                  child: Text(exporting ? l10n.menuExport : l10n.close)),
            ]),
          ]);
        }),
      ) ??
      false;
}
