import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/export.dart';
import '../src/rust/api/state.dart';
import '../widgets/controls.dart';

class ExportSample extends StatefulWidget {
  final int revision;
  final CompositionReference comp;
  final String extension;
  final bool enabled;
  final (BridgeExportSpec, int, int) Function() sample;

  const ExportSample(
      {super.key,
      required this.revision,
      required this.comp,
      required this.extension,
      required this.enabled,
      required this.sample});

  @override
  State<ExportSample> createState() => _ExportSampleState();
}

class _ExportSampleState extends State<ExportSample> {
  ui.Image? _source;
  ui.Image? _output;
  bool _before = false;
  String? _working;
  String? _error;

  void _clear() {
    _source?.dispose();
    _output?.dispose();
    _output = _source = null;
    _error = null;
    _before = false;
  }

  @override
  void didUpdateWidget(ExportSample oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.revision != oldWidget.revision) _clear();
  }

  @override
  void dispose() {
    _clear();
    super.dispose();
  }

  Future<ui.Image> _decode(BridgeRenderedFrame? frame) {
    if (frame == null || frame.width == 0) throw l10n.vectorPreviewFailed;
    final image = Completer<ui.Image>();
    ui.decodeImageFromPixels(frame.rgba, frame.width, frame.height,
        ui.PixelFormat.rgba8888, image.complete);
    return image.future;
  }

  Future<void> _compare() async {
    final (settings, at, frame) = widget.sample();
    final revision = widget.revision;
    final comp = widget.comp;
    final extension = widget.extension;
    setState(() {
      _clear();
      _working = l10n.previewPreparing;
    });
    Directory? folder;
    ui.Image? source;
    ui.Image? output;
    try {
      folder = await Directory.systemTemp.createTemp('lumit-sample-');
      if (!mounted || revision != widget.revision) return;
      final path = '${folder.path}/sample.$extension';
      comp.startExport(path: path, spec: settings);
      while (true) {
        await Future<void>.delayed(const Duration(milliseconds: 125));
        final status = exportPoll();
        if (status is BridgeExportState_Running) {
          if (mounted) {
            setState(() => _working = l10n.exportingFrame(
                '${status.frame}', '${status.total}', status.encoder));
          }
          continue;
        }
        if (status is BridgeExportState_Failed) throw status.error;
        if (status is! BridgeExportState_Done || !await File(path).exists()) {
          throw l10n.vectorPreviewFailed;
        }
        break;
      }
      if (!mounted || revision != widget.revision) return;
      final scratch = LumitBridgeState.newProject();
      try {
        final file = scratch.importFootage(path: path);
        output =
            await _decode(await file.thumbnail(maxEdge: 1920, frame: frame));
      } finally {
        scratch.close();
      }
      source = await _decode(await comp.thumbnail(maxEdge: 1920, frame: at));
      if (!mounted || revision != widget.revision) return;
      _source = source;
      _output = output;
      source = output = null;
    } catch (e) {
      if (mounted && revision == widget.revision) {
        _error = l10n.exportFailed('$e');
      }
    } finally {
      source?.dispose();
      output?.dispose();
      if (mounted) setState(() => _working = null);
      try {
        await folder?.delete(recursive: true);
      } on FileSystemException catch (error) {
        debugPrint(error.message);
      }
    }
  }

  @override
  Widget build(BuildContext context) => Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(spacing: 6, runSpacing: 4, children: [
            HouseButton(
              onPressed: widget.enabled && _working == null ? _compare : null,
              child: Text(l10n.exportCompareSample),
            ),
            if (_output != null) ...[
              HouseButton(
                  primary: _before,
                  onPressed: () => setState(() => _before = true),
                  child: Text(l10n.sourceTitle)),
              HouseButton(
                  primary: !_before,
                  onPressed: () => setState(() => _before = false),
                  child: Text(l10n.fxOutput)),
              HouseButton(
                  onPressed: () => setState(_clear), child: Text(l10n.close)),
            ],
          ]),
          if (_working ?? _error case final text?) Text(text),
          if (_output != null)
            AspectRatio(
                aspectRatio: 16 / 9,
                child: RawImage(
                    image: _before ? _source : _output, fit: BoxFit.contain)),
        ],
      );
}
