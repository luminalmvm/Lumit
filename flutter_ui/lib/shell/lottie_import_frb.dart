// Lottie, SVG and EPS files on their way in. Import footage and a drop on the
// window hand every path here first: those go to the engine's own imports,
// which make a composition of each, and the rest carry on to the footage.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart' show CompositionReference;
import 'package:lumit_flutter/src/rust/api/connections.dart' show mayOpen;
import 'package:lumit_flutter/src/rust/api/import.dart';
import 'package:lumit_flutter/src/rust/api/vector.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../main.dart';
import '../state/media_library.dart' show assetName;
import '../widgets/controls.dart';
import 'ae_report_frb.dart';
import 'question_window.dart';

/// Import the Lottie, SVG and EPS files among [paths] and answer the others. The
/// last Lottie composition made is fronted with [front], a drawing's is only filed,
/// and an import that changed or left something out shows the import report.
Future<List<String>> importLottieFrb(
  BuildContext context,
  LumitState app,
  List<String> paths, {
  bool front = true,
  List<CompositionReference>? comps,
}) async {
  final project = app.project;
  if (project == null) return paths;
  final rest = <String>[];
  var brought = false;
  final answers = <String, bool?>{};
  final release = app.holdHistory();
  try {
    for (final path in paths) {
      // Only a .json, .lottie, .svg or .eps can be one, so only those are asked
      // about: the rest go on in the order they came, without a round trip.
      final dot = path.lastIndexOf('.');
      final named = dot < 0 ? '' : path.substring(dot + 1).toLowerCase();
      final ext = named == 'svgz' ? 'svg' : named;
      final drawing = ext == 'svg' || ext == 'eps';
      if (!mayOpen(path: path) ||
          !drawing &&
              ((ext != 'json' && ext != 'lottie') ||
                  !await isLottieFile(path: path))) {
        rest.add(path);
        continue;
      }
      if (drawing && !answers.containsKey(ext)) {
        answers[ext] = context.mounted ? await _askLayers(context, ext) : null;
      }
      final perPath = answers[ext];
      if (drawing && perPath == null) continue;
      try {
        final made = switch (ext) {
          'svg' => await project.importSvg(path: path, perPath: perPath!),
          'eps' => await app.withBusyCard(
              l10n.importingFiles(1),
              (progress) => project.importEps(
                  path: path, perPath: perPath!, onProgress: progress),
              cancel: cancelImport,
              cancelLabel: l10n.cancelImport,
              after: const Duration(milliseconds: 300),
            ),
          _ => await project.importLottie(path: path),
        };
        if (made == null) continue;
        brought = true;
        comps?.add(made.comp);
        // The rest still come in when the caller has gone. Only fronting the
        // comp and showing the report need it.
        if (!context.mounted) continue;
        if (front && !drawing) context.read<LumitUiState>().setSelectedComp(made.comp);
        if (made.report.rows.isNotEmpty) {
          await showAeImportReport(context: context, report: made.report);
        }
      } catch (error) {
        app.postNotice(l10n.couldNotOpen(assetName(path)), error: true, cause: error);
      }
    }
  } finally {
    release();
  }
  if (brought) app.notifyDocumentChanged();
  return rest;
}

Future<bool> asOneImport(LumitState app, Future<bool> Function() body) async {
  final project = app.project;
  if (project == null) return body();
  project.beginUndoGroup();
  final release = app.holdHistory();
  try {
    return await body();
  } finally {
    try {
      project.endUndoGroup();
    } catch (_) {}
    release();
  }
}

Future<bool?> _askLayers(BuildContext context, String ext) async {
  return showLumitModal<bool>(
    context: context,
    builder: (close) => QuestionWindow(
      title: ext == 'eps' ? l10n.epsImportTitle : l10n.svgImportTitle,
      width: 460,
      keyPrefix: '$ext-import',
      onClose: () => close(null),
      leading:
          questionPlain('$ext-import-cancel', l10n.cancel, () => close(null)),
      actions: [
        questionPlain(
            '$ext-import-paths', l10n.svgImportPaths, () => close(true)),
        questionFilled(
            '$ext-import-parts', l10n.svgImportParts, () => close(false)),
      ],
    ),
  );
}
