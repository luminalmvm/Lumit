import 'dart:async';
import 'dart:ui' as pixels;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/finished.dart';
import 'package:lumit_flutter/src/rust/api/export/session.dart';
import 'package:pasteboard/pasteboard.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/export_plan.dart' show exportHalted;
import '../state/export_session.dart';
import '../state/platform.dart'
    if (dart.library.js_interop) '../state/platform_web.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart' show dialogCloseGlyph;
import 'export_queue_frb.dart' show fileSize;
import 'pro_window.dart' show writtenDay;

const Size exportRowPicture = Size(46, 28);

bool exportIsSound(String codec) => codec == 'wav' || codec == 'm4a';

class ExportRowPicture extends StatefulWidget {
  const ExportRowPicture(
      {super.key, required this.item, required this.live, this.onOpen});

  final BridgeExportQueueItem item;
  final ExportSession? live;
  final VoidCallback? onOpen;

  @override
  State<ExportRowPicture> createState() => _ExportRowPictureState();
}

class _ExportRowPictureState extends State<ExportRowPicture>
    with AutomaticKeepAliveClientMixin {
  pixels.Image? _image;
  int _asked = 0;
  bool _follows = false;
  Object? _shape;

  @override
  bool get wantKeepAlive => _image != null;

  bool _runs(ExportRowPicture of) =>
      of.item.state is BridgeExportQueueState_Running;

  bool _finished(ExportRowPicture of) =>
      of.item.state is BridgeExportQueueState_Done && !of.item.facts.missing;

  @override
  void initState() {
    super.initState();
    _runs(widget) ? _follow() : unawaited(_load());
  }

  @override
  void didUpdateWidget(ExportRowPicture old) {
    super.didUpdateWidget(old);
    if (_runs(widget)) return _follow();
    _leave();
    final updated = old.item.facts.edited && !widget.item.facts.edited ||
        _shapeOf(widget.item) != _shape;
    if (_finished(old) != _finished(widget) ||
        old.item.path != widget.item.path ||
        updated && !_finished(widget)) {
      unawaited(_load());
    }
  }

  Object? _shapeOf(BridgeExportQueueItem item) {
    if (item.state is! BridgeExportQueueState_Waiting) return _shape;
    final spec = exportQueueSpec(id: item.id);
    if (spec == null) return _shape;
    return (
      (spec.width, spec.height, spec.fill, spec.alphaChannel),
      (spec.cropTop, spec.cropLeft, spec.cropBottom, spec.cropRight),
      spec.useRegionOfInterest,
    );
  }

  void _follow() {
    if (_follows) return;
    _follows = true;
    _asked++;
    widget.live?.addListener(_heard);
  }

  void _leave() {
    if (_follows) widget.live?.removeListener(_heard);
    _follows = false;
  }

  void _heard() {
    if (widget.live?.image?.clone() case final frame?) _show(frame);
  }

  void _show(pixels.Image image) {
    final was = _image;
    setState(() => _image = image);
    was?.dispose();
    updateKeepAlive();
  }

  Future<void> _load() async {
    final item = widget.item;
    _shape = _shapeOf(item);
    final gone =
        item.state is BridgeExportQueueState_Done && item.facts.missing;
    if (exportIsSound(item.codec) || item.job.isNotEmpty || gone) return;
    final asked = ++_asked;
    try {
      final frame = await exportQueuePicture(id: item.id, maxEdge: 138);
      if (frame == null || !mounted || asked != _asked) return;
      final image =
          await decodeExportFrame(frame.rgba, frame.width, frame.height);
      mounted && asked == _asked ? _show(image) : image.dispose();
    } catch (_) {}
  }

  @override
  void dispose() {
    _leave();
    _image?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    final t = ThemeScope.of(context).theme;
    final image = _image;
    final face = SizedBox.fromSize(
      size: exportRowPicture,
      child: Center(
        child: image != null
            ? ClipRRect(
                borderRadius: BorderRadius.circular(t.m.rSm / 2),
                child: AspectRatio(
                    aspectRatio: image.width / image.height,
                    child: RawImage(image: image, fit: BoxFit.contain)),
              )
            : glyph.LumitIcon(
                exportIsSound(widget.item.codec)
                    ? LumitIcons.audioFile
                    : LumitIcons.composition,
                size: 15,
                colour: t.textMuted),
      ),
    );
    final open = widget.onOpen;
    if (open == null) return face;
    return LumitTooltip(
      message: l10n.exportOpenFile,
      child: HoverMark(
        onPressed: open,
        builder: (context, lit) =>
            Stack(alignment: Alignment.center, children: [
          Opacity(opacity: 1 - lit * 0.5, child: face),
          if (lit > 0)
            Opacity(
              opacity: lit,
              child: glyph.LumitIcon(LumitIcons.play,
                  size: 13,
                  colour: t.textPrimary,
                  semanticLabel: l10n.exportOpenFile),
            ),
        ]),
      ),
    );
  }
}

Widget exportMark(
        LumitTheme t, String icon, String label, VoidCallback? press,
        {Key? key}) =>
    LumitTooltip(
      message: label,
      child: HouseButton(
        key: key,
        small: true,
        frameless: true,
        padding: const EdgeInsets.all(4),
        onPressed: press,
        child: glyph.LumitIcon(icon,
            size: dialogCloseGlyph,
            colour: press == null ? t.textDisabled : t.textMuted,
            semanticLabel: label),
      ),
    );

String exportDoneLine(BridgeExportQueueItem item) {
  final state = item.state as BridgeExportQueueState_Done;
  final facts = item.facts;
  return [
    if (facts.missing)
      l10n.exportFileMissing
    else if (state.bytes > 0)
      fileSize(state.bytes),
    _when(facts, state.seconds),
    if (facts.edited) l10n.exportEditedSince,
  ].join(' · ');
}

String _when(BridgeExportFacts facts, int seconds) {
  final now = DateTime.now();
  final at = DateTime.fromMillisecondsSinceEpoch(facts.ended * 1000);
  final days = DateTime(now.year, now.month, now.day)
      .difference(DateTime(at.year, at.month, at.day))
      .inHours;
  if (facts.ended > 0 && days > 12) {
    return days < 36 ? l10n.backupDayYesterday : writtenDay(at);
  }
  return exportTook(seconds);
}

String exportTook(int seconds) => seconds < 60
    ? l10n.exportTookSeconds('${seconds < 1 ? 1 : seconds}')
    : l10n.exportTookMinutes('${seconds ~/ 60}', '${seconds % 60}');

String exportHaltedWhy(BridgeExportQueueItem item) {
  final BridgeExportStopped(:full, :needs, :free) = item.stopped!;
  if (needs > 0) return l10n.exportCheckRoom(fileSize(needs), fileSize(free));
  if (full) {
    final drive = _drive(item.path);
    return drive == null ? l10n.exportNoSpace : l10n.exportDriveFull(drive);
  }
  return switch (item.state) {
    BridgeExportQueueState_Failed(:final error) => exportErrorWords(error),
    _ => l10n.exportStopped,
  };
}

String exportFailedWord(BridgeExportQueueItem item) {
  if (exportHalted(item)) return l10n.exportStopped;
  final part = item.partly;
  if (part == null) return l10n.exportQueueFailed;
  final done = part.finished.length;
  return [
    l10n.exportQueueRunDone(done, done + part.failed.length),
    l10n.exportQueueRunFailed(part.failed.length),
  ].join(' · ');
}

String exportFailedNotice(BridgeExportQueueItem? item, String error) {
  final failed = item?.partly?.failed ?? [if (item != null) item.path];
  return l10n.exportFailed(switch (failed) {
    [] => exportErrorWords(error),
    [final file] => file.split(RegExp(r'[/\\]')).last,
    final several => l10n.templateRowsFiles(several.length),
  });
}

String exportErrorWords(String error) => switch (error) {
      'cancelled' => l10n.exportCancelled,
      'the folder is missing' => l10n.exportFolderMissing,
      _ => error
          .replaceAll(_engineStep, '')
          .replaceAllMapped(_ffmpegCode, (said) => said[1]!)
          .replaceAll(_plainCode, ''),
    };

final _engineStep = RegExp(
    r'\b(?:ffmpeg|io|export(?: writer| renderer)?): '
    r'(?:[^:;`]+: (?=AVERROR\(|[^:;]+ \(os error ))?');
final _ffmpegCode = RegExp(r'AVERROR\(-?\d+\): `([^`]*)`');
final _plainCode = RegExp(r'\.? \((?:os error \d+\)|-\d+\)(?=$|;))');

String? _drive(String path) {
  if (Platform.isWindows) {
    return path.length > 1 && path[1] == ':' ? path.substring(0, 2) : null;
  }
  final parts = path.split('/').skip(1).toList();
  final at = parts.indexWhere((p) => const {'Volumes', 'media', 'mnt'}.contains(p));
  final name = at + (at >= 0 && parts[at] == 'media' ? 2 : 1);
  return at < 0 || at > 1 || name >= parts.length - 1
      ? null
      : parts[name];
}

Future<bool> copyExport(int id) async {
  final files = await exportQueueFiles(id: id);
  if (files.isEmpty) return false;
  return Pasteboard.writeFiles(Platform.isLinux
      ? [for (final file in files) Uri.file(file).path]
      : files);
}
