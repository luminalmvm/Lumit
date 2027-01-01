// The recovery dialogue, on the flutter_rust_bridge API.
//
// Offered when a project is opened and the engine finds work beside it that the
// saved file does not contain: rotating autosaves, and a crash journal of edits
// made since the last save.
//
// **The three buttons are the choice**, in the order they lose the most first.
//
// **An autosave and the journal are not the same thing.** An autosave is a
// whole document written on a timer — opening one loses whatever happened after
// it. The journal is the edits themselves, replayed onto the saved file, so it
// recovers everything up to the moment things stopped. That is the whole reason
// *Restore Changes* is the default, and the tooltips carry the difference
// for anyone who wants it in words.

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/import.dart' show cancelImport;
import 'package:lumit_flutter/src/rust/api/shell.dart';
import 'package:lumit_flutter/src/rust/api/state.dart' show ScopedChange;

import '../l10n/strings.dart';
import '../state/usage_data.dart' show UsageData;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';

enum RecoveryChoice { journal, autosave, discard }

/// The frame this dialogue takes.
///
/// The three buttons on one line need **492**, which is not a narrow window by
/// any reading.
///
/// So the actions stack (§12A.6 step 2 — a run that will not fit drops to
/// another line rather than eliding its words), and the width falls to the
/// owner's own ≈350. At 350 the body has 322: the sentence sets in two lines,
/// and each full-width button has more than twice the room its label needs, so
/// no translation of these three phrases can clip.
const double recoveryDialogWidth = 350;

/// Offer recovery for `projectPath`. Returns null when there is nothing to
/// recover, so the caller can open the project normally without a dialogue
/// nobody needed.
///
/// [crashed] is the offer made as a project opens with a crash's edits still
/// in its journal. There is then something to restore whether or not there is
/// an autosave, and an answer other than restoring them throws them away, so
/// the question is not asked again and they never come back under new edits.
Future<RecoveryChoice?> showRecoveryDialogFrb({
  required BuildContext context,
  required LumitState state,
  required String projectPath,
  bool crashed = false,
  bool neverSaved = false,
}) async {
  void discard() {
    if (neverSaved) {
      unawaited(discardNeverSaved());
    } else if (crashed) {
      state.project?.discardJournal();
    }
  }

  final autosaves = listAutosaves(project: projectPath);
  if (autosaves.isEmpty && !crashed) return null;
  if (!context.mounted) return null;

  final ui = context.read<LumitUiState>();
  if (crashed) state.recoveryPending = true;
  final choice = await showLumitModal<RecoveryChoice>(
    context: context,
    id: 'recovery',
    builder: (close) => _RecoveryDialog(
        onChoose: close,
        hasAutosave: autosaves.isNotEmpty,
        hasFile: !neverSaved),
  );
  state.recoveryPending = false;
  if (choice == null) {
    // Closed without picking one. After a crash that is still an answer
    // other than restoring, so the edits go: left in the journal they would
    // sit under whatever is done next and come back on top of it.
    if (!neverSaved) discard();
    return null;
  }

  switch (choice) {
    case RecoveryChoice.journal:
    case RecoveryChoice.autosave when neverSaved:
      final project = state.project;
      if (project == null) break;
      BridgeRecovery? restored;
      try {
        restored = await state.withBusyCard(
          l10n.recoveryRestoring,
          (progress) => neverSaved
              ? project.restoreNeverSaved(
                  autosave: choice == RecoveryChoice.autosave,
                  onProgress: progress)
              : project.restoreJournal(
                  projectPath: projectPath, onProgress: progress),
          cancel: cancelImport,
          after: const Duration(milliseconds: 300),
        );
      } catch (error) {
        state.postNotice(l10n.recoveryFailed,
            error: true, cause: error, path: neverSaved ? null : projectPath);
      }
      // Stopped, so the edits are still in the journal. The question is put
      // again now: left there under an open project, the next edit would
      // land on top of them.
      if (restored == null || restored.cancelled) {
        if (!context.mounted) return null;
        return showRecoveryDialogFrb(
            context: context,
            state: state,
            projectPath: projectPath,
            crashed: crashed,
            neverSaved: neverSaved);
      }
      if (!identical(state.project, project)) return null;
      if (restored.replayed < restored.found) {
        state.postNotice(l10n.recoveryPartial, error: true);
      }
      state.sharingLetGo();
      state.handleChange(ScopedChange(project: project, items: true, local: false));
      ui.restoreRecoveredSession();
      UsageData.note('stability', 'recovered');
    case RecoveryChoice.autosave:
      final before = state.project;
      await state.openProject(autosaves.first.path, recover: false);
      if (crashed && identical(state.project, before)) {
        if (!context.mounted) return null;
        return showRecoveryDialogFrb(
            context: context,
            state: state,
            projectPath: projectPath,
            crashed: crashed);
      }
      UsageData.note('stability', 'recovered');
    case RecoveryChoice.discard:
      discard();
  }
  state.notifyDocumentChanged();
  return choice;
}

class _RecoveryDialog extends StatelessWidget {
  final ValueChanged<RecoveryChoice?> onChoose;

  final bool hasAutosave;

  final bool hasFile;

  const _RecoveryDialog(
      {required this.onChoose, this.hasAutosave = true, this.hasFile = true});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DialogFrame(
      width: recoveryDialogWidth,
      children: [
        dialogTitleBar(
          t,
          title: l10n.recoveryTitle,
          onClose: () => onChoose(null),
          keyPrefix: 'recover',
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(
              dialogPadding, dialogPadding, dialogPadding, dialogPadding),
          child: Text(l10n.recoveryQuestion, style: t.body),
        ),
        dialogFooter(
          t,
          keyPrefix: 'recover',
          stacked: true,
          actions: [
            _button(t, 'recover-discard', l10n.recoveryRestoreNone,
                hasFile ? l10n.tipRecoverNone : null, RecoveryChoice.discard),
            if (hasAutosave)
              _button(t, 'recover-autosave', l10n.recoveryRestoreAutosave,
                  l10n.tipRecoverAutosave, RecoveryChoice.autosave),
            _button(t, 'recover-journal', l10n.recoveryRestoreAll,
                l10n.tipRecoverAll, RecoveryChoice.journal,
                primary: true),
          ],
        ),
      ],
    );
  }

  Widget _button(
    LumitTheme t,
    String key,
    String label,
    String? tip,
    RecoveryChoice choice, {
    bool primary = false,
  }) {
    final button = HouseButton(
      key: ValueKey<String>(key),
      primary: primary,
      autofocus: primary,
      padding: EdgeInsets.symmetric(horizontal: primary ? 16 : 12),
      onPressed: () => onChoose(choice),
      child: Text(label),
    );
    return tip == null ? button : LumitTooltip(message: tip, child: button);
  }
}
