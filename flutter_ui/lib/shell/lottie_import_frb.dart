// Lottie and SVG files on their way in. Import footage and a drop on the
// window hand every path here first: those go to the engine's own imports,
// which make a composition of each, and the rest carry on to the footage.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/vector.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../main.dart';
import '../widgets/controls.dart';
import 'ae_report_frb.dart';
import 'question_window.dart';

/// Import the Lottie and SVG files among [paths] and answer the others. The
/// last Lottie composition made is fronted with [front], an SVG's is only filed,
/// and an import that changed or left something out shows the import report.
Future<List<String>> importLottieFrb(
  BuildContext context,
  LumitState app,
  List<String> paths, {
  bool front = true,
}) async {
  final project = app.project;
  if (project == null) return paths;
  final rest = <String>[];
  var brought = false;
  bool? perPath;
  var skipSvg = false;
  final release = app.holdHistory();
  try {
    for (final path in paths) {
      // Only a .json, a .lottie or an .svg can be one, so only those are asked
      // about: the rest go on in the order they came, without a round trip.
      final dot = path.lastIndexOf('.');
      final ext = dot < 0 ? '' : path.substring(dot + 1).toLowerCase();
      final svg = ext == 'svg';
      if (!svg &&
          ((ext != 'json' && ext != 'lottie') ||
              !await isLottieFile(path: path))) {
        rest.add(path);
        continue;
      }
      if (svg && perPath == null) {
        perPath = context.mounted ? await _askSvgLayers(context) : null;
        if (perPath == null) {
          perPath = false;
          skipSvg = true;
        }
      }
      if (svg && skipSvg) continue;
      try {
        final made = svg
            ? await project.importSvg(path: path, perPath: perPath ?? false)
            : await project.importLottie(path: path);
        brought = true;
        // The rest still come in when the caller has gone. Only fronting the
        // comp and showing the report need it.
        if (!context.mounted) continue;
        if (front && !svg) context.read<LumitUiState>().setSelectedComp(made.comp);
        if (made.report.rows.isNotEmpty) {
          await showAeImportReport(context: context, report: made.report);
        }
      } catch (_) {
        app.postNotice(l10n.couldNotOpen(path), error: true);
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

Future<bool?> _askSvgLayers(BuildContext context) async {
  return showLumitModal<bool>(
    context: context,
    builder: (close) => QuestionWindow(
      title: l10n.svgImportTitle,
      width: 460,
      keyPrefix: 'svg-import',
      onClose: () => close(null),
      leading:
          questionPlain('svg-import-cancel', l10n.cancel, () => close(null)),
      actions: [
        questionPlain(
            'svg-import-paths', l10n.svgImportPaths, () => close(true)),
        questionFilled(
            'svg-import-parts', l10n.svgImportParts, () => close(false)),
      ],
    ),
  );
}
