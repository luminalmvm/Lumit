// Lottie and SVG files on their way in. Import footage and a drop on the
// window hand every path here first: the Lottie and SVG ones go to the
// engine's own imports, which make a composition of each, and the rest carry
// on to the footage import.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/vector.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../main.dart';
import '../widgets/controls.dart';
import 'ae_report_frb.dart';
import 'question_window.dart';

/// Import the Lottie and SVG files among [paths] and answer the others. The
/// last Lottie composition made is fronted; an SVG's composition is filed
/// without being opened. An import that changed or left something out shows
/// the import report.
Future<List<String>> importLottieFrb(
    BuildContext context, LumitState app, List<String> paths) async {
  final project = app.project;
  if (project == null) return paths;
  final rest = <String>[];
  var brought = false;
  // Asked once for every SVG in the batch, before the first one.
  bool? perPath;
  var skipSvg = false;
  for (final path in paths) {
    // Only a .json, a .lottie or an .svg can be one, so only those are asked
    // about: the rest go on their way without a round trip, in the order
    // they came.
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
      if (!context.mounted) break;
      perPath = await _askSvgLayers(context);
      // Cancelled: the SVGs stay out, the rest still come in.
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
      if (!svg) context.read<LumitUiState>().setSelectedComp(made.comp);
      if (made.report.rows.isNotEmpty) {
        await showAeImportReport(context: context, report: made.report);
      }
    } catch (_) {
      app.postNotice(l10n.couldNotOpen(path), error: true);
    }
  }
  if (brought) app.notifyDocumentChanged();
  return rest;
}

/// The last answer, offered first the next time.
bool _lastPerPath = false;

/// Each part or each path a layer, or null when the question was closed.
Future<bool?> _askSvgLayers(BuildContext context) async {
  final last = _lastPerPath;
  final picked = await showLumitModal<bool>(
    context: context,
    builder: (close) => QuestionWindow(
      title: l10n.svgImportTitle,
      summary: l10n.svgImportQuestion,
      keyPrefix: 'svg-import',
      onClose: () => close(null),
      actions: [
        questionPlain('svg-import-cancel', l10n.cancel, () => close(null)),
        if (last)
          questionPlain(
              'svg-import-parts', l10n.svgImportParts, () => close(false))
        else
          questionFilled(
              'svg-import-parts', l10n.svgImportParts, () => close(false)),
        if (last)
          questionFilled(
              'svg-import-paths', l10n.svgImportPaths, () => close(true))
        else
          questionPlain(
              'svg-import-paths', l10n.svgImportPaths, () => close(true)),
      ],
    ),
  );
  if (picked != null) _lastPerPath = picked;
  return picked;
}
