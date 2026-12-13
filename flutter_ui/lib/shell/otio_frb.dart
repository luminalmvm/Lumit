import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/otio.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/app_state.dart';
import '../state/dock.dart';
import '../state/file_dialogs.dart';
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
  } catch (_) {
    app.postNotice(l10n.otioImportFailed, error: true);
  }
}

Future<void> exportOtioFrb(
    BuildContext context, LumitState app, CompositionReference comp) async {
  try {
    final path = await pickExportSaveLocation(
      '${comp.getSettings().name}.otio',
      extension: 'otio',
      label: l10n.otioFileType,
    );
    if (path == null || !context.mounted) return;
    final transfer = OtioTransfer();
    final issues = await app.withBusyCard(
      l10n.otioExporting,
      (progress) => transfer.writeTimeline(
          composition: comp, path: path, onProgress: progress),
      cancel: transfer.cancel,
      after: const Duration(milliseconds: 150),
    );
    if (issues == null || !context.mounted) return;
    app.postNotice(l10n.otioExported);
    await _report(context, issues);
  } catch (_) {
    app.postNotice(l10n.otioExportFailed, error: true);
  }
}

Future<void> _report(BuildContext context, List<BridgeOtioIssue> issues) async {
  if (issues.isEmpty) return;
  await showLumitModal<void>(
    context: context,
    id: 'otio-report',
    initialSize:
        Size(520, (110.0 + issues.length * 38).clamp(240.0, 480.0).toDouble()),
    builder: (close) => Builder(builder: (context) {
      final t = ThemeScope.of(context).theme;
      return DialogFrame(children: [
        dialogTitleBar(t,
            title: l10n.otioReport,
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
                BridgeOtioIssueKind.media => l10n.otioMissingMedia(issue.name),
                BridgeOtioIssueKind.feature =>
                  l10n.otioUnsupportedFeature(issue.name),
                BridgeOtioIssueKind.transition =>
                  l10n.otioAdjustedTransition(issue.name),
                BridgeOtioIssueKind.settings => l10n.otioDefaultSize,
              };
              return Text(message, style: t.body);
            },
          ),
        ),
        dialogFooter(t, keyPrefix: 'otio-report', actions: [
          HouseButton(
              primary: true,
              onPressed: () => close(null),
              child: Text(l10n.close)),
        ]),
      ]);
    }),
  );
}
