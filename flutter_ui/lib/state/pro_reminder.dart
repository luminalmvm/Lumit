import 'dart:async';

import 'package:flutter/foundation.dart' show VoidCallback, kIsWeb;

import '../l10n/strings.dart';
import 'app_state.dart';
import 'ui_state.dart';

const Duration proReminderFirst = Duration(days: 7);
const Duration proReminderEvery = Duration(days: 21);
const Duration _settle = Duration(seconds: 45);

Timer? scheduleProReminder(
    LumitState app, LumitUiState ui, VoidCallback onSee) {
  if (kIsWeb) return null;
  return Timer(_settle, () => remindAboutPro(app, ui, onSee));
}

void remindAboutPro(LumitState app, LumitUiState ui, VoidCallback onSee,
    {DateTime? now}) {
  final workspace = ui.workspace;
  if (ui.account.pro || !workspace.firstRunDone || !workspace.tourDone) return;
  final at = now ?? DateTime.now();
  final due = workspace.proReminderDue;
  if (due != null && at.isBefore(due)) return;
  workspace.proReminderDue =
      at.add(due == null ? proReminderFirst : proReminderEvery);
  workspace.settingsChanged();
  if (due == null) return;
  app.postNotice(l10n.proReminder,
      sticky: true, action: l10n.proBuy, onTap: onSee);
}
