import 'dart:async';
import 'dart:math';
import 'dart:ui' as pixels show Image;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/files.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../panels/export_strip.dart';
import '../panels/layer_fold_frb.dart' show isModifiedClick;
import '../panels/timeline_extras_frb.dart' show showMenuAt;
import '../state/comp_time.dart' show regionsOf;
import '../state/export_delivery.dart' show exportIsSound;
import '../state/export_plan.dart';
import '../state/export_session.dart';
import '../state/ui_state.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/middle_ellipsis.dart';
import 'dialog_frame.dart';
import 'export_dialog_frb.dart'
    show exportEnding, exportEndings, exportFormatName, exportRate;
import 'export_presets.dart';
import 'export_queue_frb.dart' show ExportKeyRow, fileSize;
import 'export_queue_rows.dart';

const double _rowHeight = 44;
const double _headHeight = 30;
const double exportFilesLeast = _headHeight * 2 + _rowHeight + 8;
const double exportFilesShort = 440;

String exportSpanLabel(ExportSpan span, (int, int)? work, int first) =>
    switch (span) {
      ExportSpan.workArea => work == null
          ? l10n.exportSpanWholeComp
          : l10n.exportSpanWorkArea(
              '${first + work.$1}', '${first + work.$2 - 1}'),
      ExportSpan.wholeComp => l10n.exportSpanWholeComp,
      ExportSpan.edit => l10n.exportSpanEdit,
      ExportSpan.region => l10n.exportSpanRegion,
      ExportSpan.regions => l10n.exportSpanRegions,
      ExportSpan.custom => l10n.custom,
    };

typedef _Kind = ({String? preset, String? codec});

class ExportFiles extends StatefulWidget {
  const ExportFiles(
      {super.key, required this.list, required this.ui, this.read});

  final ExportList list;
  final LumitUiState ui;
  final ExportStill? read;

  @override
  State<ExportFiles> createState() => _ExportFilesState();
}

class _ExportFilesState extends State<ExportFiles> {
  late final ExportList _list = widget.list;
  late final ExportSession _session = widget.ui.exportSession;
  late final _strip = widget.read == null
      ? ExportStrip(resting: _resting)
      : ExportStrip(resting: _resting, read: widget.read!);
  final _name = TextEditingController();
  final _nameFocus = FocusNode();
  ExportFile? _naming;
  ExportFile? _stepped;
  bool _inserting = false;
  TextEditingValue _typed = TextEditingValue.empty;

  bool _resting() =>
      widget.ui.playing.value || _session.delivery.active != null;

  void _wake() => unawaited(_strip.fill());

  @override
  void initState() {
    super.initState();
    _list.watch();
    _session.watchQueue();
    widget.ui.playing.addListener(_wake);
    _session.delivery.addListener(_wake);
    _name.addListener(_typing);
  }

  @override
  void dispose() {
    widget.ui.playing.removeListener(_wake);
    _session.delivery.removeListener(_wake);
    _session.releaseQueue();
    _list.release();
    _strip.dispose();
    _name.dispose();
    _nameFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return ListenableBuilder(
      listenable: Listenable.merge([_list, _session.rows, _session.beside]),
      builder: (context, _) {
        final rows = _session.rows.value;
        final front = _list.group;
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Flexible(
              child: EdgeFade(
                axis: Axis.vertical,
                child: SingleChildScrollView(
                  primary: false,
                  padding: const EdgeInsets.fromLTRB(6, 4, 6, 0),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      for (final of in _list.groups)
                        if (of == front) ...[
                          _head(t, of),
                          _files(t, of, rows),
                        ] else
                          _shut(t, of, rows),
                    ],
                  ),
                ),
              ),
            ),
            _adds(t, front),
          ],
        );
      },
    );
  }

  Widget _text(String text, TextStyle style) => Text(text,
      style: style, maxLines: 1, softWrap: false, overflow: TextOverflow.fade);

  Widget _head(LumitTheme t, ExportGroup of) {
    final (start, end) = of.range;
    final seconds = of.fps <= 0 ? 0.0 : (end - start) / of.fps;
    return SizedBox(
      height: _headHeight,
      child: Row(children: [
        Expanded(
          child: Align(
            alignment: AlignmentDirectional.centerStart,
            child: _opens(
              t,
              const ValueKey('export-comp'),
              [
                glyph.LumitIcon(LumitIcons.composition,
                    size: 14, colour: t.textMuted),
                const SizedBox(width: 6),
                Flexible(child: MiddleEllipsis(of.name, style: t.bodyStrong)),
              ],
              (close) =>
                  _comps(close, _list.app.comps(), _session.show, of.comp),
            ),
          ),
        ),
        const SizedBox(width: 8),
        ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 180),
          child: _opens(
            t,
            const ValueKey('export-span'),
            [
              Flexible(
                child: _text(exportSpanLabel(of.span, of.timing.work, of.timing.start),
                    t.body.copyWith(color: t.textSecondary)),
              ),
            ],
            (close) => _spans(close, of),
          ),
        ),
        const SizedBox(width: 6),
        Text(_length(seconds), style: dialogMono(t)),
        if (_list.groups.length > 1)
          exportMark(t, LumitIcons.close, l10n.exportQueueRemove,
              () => _removeGroup(of),
              key: const ValueKey('export-comp-remove')),
      ]),
    );
  }

  static String _length(double seconds) => seconds < 60
      ? '${seconds.toStringAsFixed(1)} ${l10n.unitSymbolSeconds}'
      : '${seconds ~/ 60}:${(seconds ~/ 1 % 60).toString().padLeft(2, '0')}';

  Widget _opens(LumitTheme t, Key key, List<Widget> face,
          List<Widget> Function(VoidCallback close) rows) =>
      Builder(
        builder: (context) => HouseButton(
          key: key,
          small: true,
          frameless: true,
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
          onPressed: () => _menu(context, rows),
          child: Row(mainAxisSize: MainAxisSize.min, children: [
            ...face,
            const SizedBox(width: 5),
            Caret(colour: t.textMuted),
          ]),
        ),
      );

  void _menu(BuildContext context,
      List<Widget> Function(VoidCallback close) rows) {
    final box = context.findRenderObject()! as RenderBox;
    showMenuAt<void>(
      context: context,
      position: box.localToGlobal(Offset(0, box.size.height + 2)),
      rows: (close) => rows(() => close(null)),
    );
  }

  List<Widget> _comps(
          VoidCallback close,
          List<(CompositionReference, String)> from,
          void Function(CompositionReference comp) pick,
          [CompositionReference? now]) =>
      [
        for (final (comp, name) in from)
          MenuRow(
            key: ValueKey('export-comp-${comp.internalid}'),
            onPressed: () {
              close();
              pick(comp);
            },
            child: MenuLabel(name, ticked: now == null ? null : comp == now),
          ),
      ];

  List<Widget> _spans(VoidCallback close, ExportGroup of) {
    final page = _session.page;
    if (page == null) return const [];
    MenuRow row(String label, bool ticked, VoidCallback press, {Key? key}) =>
        MenuRow(
          key: key,
          onPressed: () {
            close();
            press();
          },
          child: MenuLabel(label, ticked: ticked),
        );
    final regions = [
      for (final region in regionsOf(of.comp))
        if (region.$2 < of.timing.limit) region,
    ];
    final range = of.range;
    final clips = page.clips;
    return [
      for (final span in page.spans)
        if (span != ExportSpan.regions && span != ExportSpan.region)
          row(exportSpanLabel(span, of.timing.work, of.timing.start), of.span == span,
              () => page.turnTo(span),
              key: ValueKey('export-span-${span.name}')),
      if (clips != null)
        row(l10n.cutMarkSelectedClips, of.span != ExportSpan.wholeComp && range == clips,
            () => page.mark(clips.$1, clips.$2)),
      if (regions.isNotEmpty) const MenuDivider(),
      for (final (label, start, end) in regions)
        row(
            label.isEmpty ? '$start - ${end - 1}' : label,
            of.span != ExportSpan.regions && range == (start, end),
            () => page.mark(start, end)),
      if (regions.isNotEmpty)
        row(l10n.exportSpanRegions, of.span == ExportSpan.regions,
            () => page.turnTo(ExportSpan.regions),
            key: const ValueKey('export-span-regions')),
    ];
  }

  Widget _shut(LumitTheme t, ExportGroup of, List<BridgeExportQueueItem> rows) {
    final size = _list.sizeOf(of.files);
    final flag = of.files.map((f) => f.flag).nonNulls.firstOrNull;
    final count = of.files.fold(0, (sum, f) => sum + of.countOf(f));
    return SizedBox(
      height: _headHeight,
      child: Row(children: [
        Expanded(
          child: HouseButton(
            key: ValueKey('export-group-${of.comp.internalid}'),
            small: true,
            frameless: true,
            padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
            onPressed: () => _session.pickFile(_list, of.files.first),
            child: Row(children: [
              glyph.LumitIcon(LumitIcons.composition,
                  size: 14, colour: t.textMuted),
              const SizedBox(width: 6),
              Flexible(child: MiddleEllipsis(of.name, style: t.bodyStrong)),
              const SizedBox(width: 8),
              Expanded(
                child: _text(l10n.templateRowsFiles(count),
                    t.body.copyWith(color: t.textMuted)),
              ),
            ]),
          ),
        ),
        if (flag != null) _flag(t, flag),
        _doing(t, of.files, size, rows),
        exportMark(t, LumitIcons.close, l10n.exportQueueRemove,
            () => _removeGroup(of)),
      ]),
    );
  }

  void _removeGroup(ExportGroup of) {
    _list.removeGroup(of);
    _session.show(_list.group.comp);
  }

  Widget _flag(LumitTheme t, String why) => Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6),
        child: LumitTooltip(
          message: why,
          child: glyph.LumitIcon(LumitIcons.missing,
              size: 13, colour: t.warning, semanticLabel: why),
        ),
      );

  Widget _doing(LumitTheme t, List<ExportFile> files, int? size,
      List<BridgeExportQueueItem> rows) {
    final at = [for (final f in files) _list.standing(f, rows)];
    String? words;
    if (at.every((s) => s != null)) {
      if (at.contains(ExportStanding.paused)) {
        words = l10n.remotePaused;
      } else if (at.contains(ExportStanding.stopped)) {
        words = l10n.exportStopped;
      } else if (at.contains(ExportStanding.running) ||
          at.contains(ExportStanding.waiting) &&
              at.contains(ExportStanding.done)) {
        final part = files.fold(0.0, (sum, f) => sum + _list.partOf(f, rows));
        words = l10n.exportQueuePercent((part * 100 / files.length).floor());
      } else if (at.contains(ExportStanding.waiting)) {
        words = l10n.exportQueueWaiting;
      }
    }
    final done = words == null && at.every((s) => s == ExportStanding.done);
    final written = done ? _written(files, rows) : null;
    final under = written == null && files.any((f) => f.under);
    return Row(mainAxisSize: MainAxisSize.min, children: [
      if (words != null)
        Text(words, style: dialogMono(t).copyWith(color: t.textSecondary))
      else if ((written ?? size) case final bytes?
          when bytes > 0 && (!under || files.length == 1))
        Text(under ? l10n.exportUnder(fileSize(bytes)) : fileSize(bytes),
            style: dialogMono(t)),
      if (done) ...[
        const SizedBox(width: 6),
        glyph.LumitIcon(LumitIcons.tick,
            size: 12, colour: t.success, semanticLabel: l10n.exportQueueDone),
      ],
      const SizedBox(width: 4),
    ]);
  }

  int? _written(List<ExportFile> files, List<BridgeExportQueueItem> rows) {
    final ids = files.expand((f) => f.jobs).toSet();
    final alone = rows.where((r) => ids.contains(r.id) && r.also.isEmpty);
    if (alone.length < ids.length) return null;
    return alone.fold<int>(
        0,
        (sum, row) => switch (row.state) {
              BridgeExportQueueState_Done(:final bytes) => sum + bytes,
              _ => sum,
            });
  }

  Widget _files(
      LumitTheme t, ExportGroup of, List<BridgeExportQueueItem> rows) {
    final edge = (_rowHeight * 2 * MediaQuery.devicePixelRatioOf(context)).ceil();
    final (start, end) = of.range;
    final middle = (start + end) ~/ 2;
    _strip.show(
        of.comp,
        widget.ui.model.revision,
        {
          for (final f in of.files)
            exportIsStill(f.format) ? of.spansOf(f).first.$2 : middle,
        }.toList(),
        edge);
    return Semantics(
      label: l10n.exportFiles,
      explicitChildNodes: true,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final file in of.files) _row(t, of, file, middle, rows),
        ],
      ),
    );
  }

  Widget _picture(LumitTheme t, ExportGroup of, ExportFile file, int middle) {
    final pictures = !exportIsSound(file.format) &&
        !exportIsStems(file.format) &&
        !exportIsCaptions(file.format);
    final at = exportIsStill(file.format) ? of.spansOf(file).first.$2 : middle;
    return SizedBox.fromSize(
      size: exportRowPicture,
      child: Center(
        child: !pictures
            ? glyph.LumitIcon(
                exportIsCaptions(file.format)
                    ? LumitIcons.text
                    : LumitIcons.audioFile,
                size: 15,
                colour: t.textMuted)
            : ListenableBuilder(
                listenable: _strip,
                builder: (context, _) {
                  final image = _strip.near(at, double.infinity);
                  final spec = file.draft?.spec;
                  final (width, height) =
                      spec == null ? (of.width, of.height) : of.sizeOf(spec);
                  return ClipRRect(
                    borderRadius: BorderRadius.circular(t.m.rSm / 2),
                    child: AspectRatio(
                      aspectRatio: max(1, width) / max(1, height),
                      child: image == null
                          ? ColoredBox(color: t.surface2)
                          : _shaped(of, spec, image),
                    ),
                  );
                },
              ),
      ),
    );
  }

  Widget _shaped(ExportGroup of, BridgeExportSpec? spec, pixels.Image image) {
    if (spec == null) return RawImage(image: image, fit: BoxFit.cover);
    final kept = of.keptBy(spec);
    double along(int before, int after) =>
        before + after == 0 ? 0 : before * 2 / (before + after) - 1;
    final picture = FittedBox(
      fit: spec.fill ? BoxFit.cover : BoxFit.contain,
      clipBehavior: Clip.hardEdge,
      child: ClipRect(
        child: Align(
          alignment: Alignment(
              along(kept.left, kept.right), along(kept.top, kept.bottom)),
          widthFactor: kept.width / max(1, of.width),
          heightFactor: kept.height / max(1, of.height),
          child: RawImage(image: image),
        ),
      ),
    );
    return spec.alphaChannel
        ? picture
        : ColoredBox(color: LumitTheme.opaqueBlack, child: picture);
  }

  String _second(ExportGroup of, ExportFile file, bool edited) {
    final spec = file.draft?.spec;
    if (spec == null) return '';
    final format = exportFormatName(file.format);
    final (width, height) = of.sizeOf(spec);
    final size = l10n.exportReadingSize('$width', '$height');
    return [
      if (edited) l10n.exportEditedSince,
      if (exportIsStems(file.format)) l10n.exportStemsEach,
      format,
      if (!exportIsSound(file.format) &&
          !exportIsStems(file.format) &&
          !exportIsCaptions(file.format)) ...[
        size,
        if (!exportIsStill(file.format))
          '${exportRate(of.rateOf(spec))} ${l10n.unitFps}',
      ],
    ].join(' · ');
  }

  int _many(ExportGroup of, ExportFile file) {
    final spec = file.draft?.spec;
    final count = of.countOf(file);
    if (spec == null || !exportIsSequence(file.format) || of.fps <= 0) {
      return count;
    }
    final (start, end) = of.range;
    return ((end - start) * of.rateOf(spec) / of.fps).round() * count;
  }

  Widget _row(LumitTheme t, ExportGroup of, ExportFile file, int middle,
      List<BridgeExportQueueItem> rows) {
    final on = file == _list.open && _list.files.length > 1 ||
        file == _session.pair?.$2;
    final leaf = (file.lands.firstOrNull ?? _list.wanted(file))
        .split(RegExp(r'[/\\]'))
        .last;
    final dot = leaf.lastIndexOf('.');
    final stem = dot < 1 ? leaf : leaf.substring(0, dot);
    final edited =
        _list.rowsOf(file, rows).any((row) => row.facts.edited);
    final second = _second(of, file, edited);
    final many = _many(of, file);
    final naming = _naming == file;
    return ExportKeyRow(
      key: ObjectKey(file),
      open: (at) => _fileMenu(file, at),
      press: () => _rename(file),
      step: (by) => _step(file, by),
      stretch: _stretch,
      back: _single,
      other: (key) => _key(file, key),
      wanted: _stepped == file,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: naming ? null : () => _press(file),
        onDoubleTap: naming ? null : () => _rename(file),
        onSecondaryTapDown: (press) => _fileMenu(file, press.globalPosition),
        child: Semantics(
          selected: on,
          child: HoverMark(
            cursor: MouseCursor.defer,
            builder: (context, lit) => Container(
              key: ValueKey('export-file-${of.files.indexOf(file)}'),
              height: _rowHeight,
              padding: const EdgeInsets.symmetric(horizontal: 6),
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(t.m.rSm),
                color: t.textPrimary
                    .withValues(alpha: on ? 0.11 : 0.035 * lit),
              ),
              child: Row(children: [
                _picture(t, of, file, middle),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (naming)
                        _nameField(t, file)
                      else
                        Row(children: [
                          Flexible(
                            child: MiddleEllipsis(stem,
                                style: t.body, tip: leaf),
                          ),
                          Text('.${exportEnding(file.format)}',
                              style: t.body.copyWith(color: t.textMuted)),
                          if (many > 1) ...[
                            const SizedBox(width: 8),
                            Text(l10n.templateRowsFiles(many),
                                style: t.small.copyWith(color: t.textMuted)),
                          ],
                        ]),
                      const SizedBox(height: 2),
                      _text(
                          naming && _name.text.contains('{')
                              ? exportNameFilled(
                                  name: _name.text,
                                  words: _list.wordsOf(file))
                              : second,
                          t.small.copyWith(color: t.textMuted)),
                    ],
                  ),
                ),
                if (file.flag case final why?) _flag(t, why),
                const SizedBox(width: 6),
                _doing(t, [file], file.bytes, rows),
                Builder(
                  builder: (context) => exportMark(
                      t, LumitIcons.more, l10n.exportPresetMore, () {
                    final box = context.findRenderObject()! as RenderBox;
                    _fileMenu(
                        file, box.localToGlobal(Offset(0, box.size.height)));
                  }, key: ValueKey('export-file-more-${of.files.indexOf(file)}')),
                ),
              ]),
            ),
          ),
        ),
      ),
    );
  }

  void _pick(ExportFile file) => _session.pickFile(_list, file);

  void _press(ExportFile file) {
    if (isModifiedClick && file == _list.open) return;
    if (isModifiedClick && _session.canPair(_list, file)) {
      _session.pairFile(_list, file);
    } else {
      _pick(file);
    }
  }

  void _stretch(int by) {
    final own = _list.group.files;
    var at = own.indexOf(_session.beside.value ?? _list.open) + by;
    while (at >= 0 && at < own.length && !_session.canPair(_list, own[at])) {
      at += by;
    }
    if (at >= 0 && at < own.length) _session.pairFile(_list, own[at]);
  }

  bool _single() {
    if (_session.pair == null) return false;
    _session.beside.value = null;
    return true;
  }

  void _step(ExportFile from, int by) {
    final own = _list.group.files;
    final at = own.indexOf(from) + by;
    if (at < 0 || at >= own.length) return;
    _pick(own[at]);
    if (_list.open != own[at]) return;
    setState(() => _stepped = own[at]);
    WidgetsBinding.instance.addPostFrameCallback((_) => _stepped = null);
  }

  bool _key(ExportFile file, LogicalKeyboardKey key) {
    if (key == LogicalKeyboardKey.f2) {
      _rename(file);
      return true;
    }
    if (key == LogicalKeyboardKey.delete ||
        key == LogicalKeyboardKey.backspace) {
      _remove(file);
      return true;
    }
    return false;
  }

  void _remove(ExportFile file) {
    _session.beside.value = null;
    _list.remove(file);
    setState(() => _stepped = _list.open);
    WidgetsBinding.instance.addPostFrameCallback((_) => _stepped = null);
    _session.show(_list.group.comp);
  }

  void _fileMenu(ExportFile file, Offset at) {
    _pick(file);
    final others = _list.canRemove && !_list.busy;
    final first = _list.groupOf(file).files.first == file;
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) {
        MenuRow row(String key, String label, VoidCallback press,
                {bool on = true}) =>
            MenuRow(
              key: ValueKey('export-file-$key'),
              enabled: on,
              onPressed: () {
                close(null);
                press();
              },
              child: MenuLabel(label, enabled: on),
            );
        return [
          row('rename', l10n.rename, () => _rename(file)),
          row('duplicate', l10n.menuDuplicate, () => _list.duplicate(file)),
          row('up', l10n.moveUp, () => _list.moveUp(file), on: !first),
          const MenuDivider(),
          row('remove', l10n.exportQueueRemove, () => _remove(file),
              on: others),
        ];
      },
    );
  }

  void _rename(ExportFile file) {
    if (_list.busy) return;
    _pick(file);
    final usual = _list.usual;
    final now = file.name.isEmpty ? usual : file.name;
    final text = now == exportNameComp ? _list.groupOf(file).name : now;
    _name.value = _typed = TextEditingValue(
        text: text,
        selection: TextSelection(baseOffset: 0, extentOffset: text.length));
    setState(() => _naming = file);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _naming == file) _nameFocus.requestFocus();
    });
  }

  void _typing() {
    final value = _name.value;
    final was = _typed;
    _typed = value;
    if (_naming == null || _inserting || !was.selection.isValid) return;
    final before = was.selection.textBefore(was.text);
    final after = was.selection.textAfter(was.text);
    if (value.text != '$before{$after') return;
    _name.value = _typed = TextEditingValue(
        text: '$before$after',
        selection: TextSelection.collapsed(offset: before.length));
    final box = _nameFocus.context?.findRenderObject();
    if (box is RenderBox) {
      unawaited(_insert(box.localToGlobal(Offset(0, box.size.height + 4))));
    }
  }

  Future<void> _insert(Offset at) async {
    final file = _naming;
    if (file == null) return;
    _inserting = true;
    final words = _list.wordsOf(file);
    final word = await showMenuAt<String>(
      context: context,
      position: at,
      rows: (close) => [
        for (final token in exportNameTokens)
          MenuRow(
            onPressed: () => close('{$token}'),
            child: Row(children: [
              Expanded(child: Text('{$token}')),
              const SizedBox(width: 16),
              Text(
                  token == 'version'
                      ? 'v1'
                      : exportNameFilled(name: '{$token}', words: words),
                  style: dialogMono(ThemeScope.of(context).theme)),
            ]),
          ),
      ],
    );
    _inserting = false;
    if (!mounted || _naming != file) return;
    if (word != null) {
      final value = _name.value;
      final (from, to) = value.selection.isValid
          ? (value.selection.start, value.selection.end)
          : (value.text.length, value.text.length);
      _name.value = TextEditingValue(
          text: value.text.replaceRange(from, to, word),
          selection: TextSelection.collapsed(offset: from + word.length));
    }
    focusAtCaret(_nameFocus, _name);
  }

  Widget _nameField(LumitTheme t, ExportFile file) => TextFieldTapRegion(
        child: Row(children: [
          Expanded(
            child: HouseTextField(
              key: const ValueKey('export-file-name'),
              controller: _name,
              focusNode: _nameFocus,
              width: double.infinity,
              fill: t.surface0,
              hint: l10n.exportPickFile,
              padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
              onSubmitted: _named,
              submitOnLostFocus: true,
              onTapOutside: () => _named(_name.text),
              onCancelled: () => setState(() => _naming = null),
            ),
          ),
          Builder(
            builder: (context) => LumitTooltip(
              message: l10n.sourceInsert,
              child: HouseButton(
                key: const ValueKey('export-file-insert'),
                small: true,
                frameless: true,
                padding: const EdgeInsets.symmetric(horizontal: 6),
                onPressed: () {
                  final box = context.findRenderObject()! as RenderBox;
                  unawaited(_insert(
                      box.localToGlobal(Offset(0, box.size.height + 2))));
                },
                child: Text('+',
                    style: t.body.copyWith(color: t.textMuted),
                    semanticsLabel: l10n.sourceInsert),
              ),
            ),
          ),
          Text('.${exportEnding(file.format)}',
              style: t.body.copyWith(color: t.textMuted)),
        ]),
      );

  void _named(String typed) {
    final file = _naming;
    if (file == null || _inserting) return;
    var name = typed.trim();
    final typedEnding =
        RegExp(r'\.([A-Za-z0-9]{2,4})$').firstMatch(name)?.group(1);
    final ending = typedEnding?.toLowerCase();
    if (ending != null &&
        exportEndings(widget.ui.workspace.addedCodecs).contains(ending)) {
      name = name.substring(0, name.length - typedEnding!.length - 1).trim();
      _session.page?.ending(ending);
    }
    setState(() => _naming = null);
    if (name.isEmpty) return;
    if (name == _list.groupOf(file).name) name = exportNameComp;
    _list.rename(file, name == _list.usual ? '' : name);
  }

  Widget _adds(LumitTheme t, ExportGroup front) {
    Widget add(String key, String label,
            void Function(BuildContext context) open) =>
        Flexible(
          child: Builder(
            builder: (context) => HouseButton(
              key: ValueKey(key),
              small: true,
              frameless: true,
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
              onPressed: _list.busy ? null : () => open(context),
              child: Row(mainAxisSize: MainAxisSize.min, children: [
                Text('+', style: t.body.copyWith(color: t.textMuted)),
                const SizedBox(width: 6),
                Flexible(
                  child: _text(label, t.body.copyWith(color: t.textSecondary)),
                ),
              ]),
            ),
          ),
        );
    final there = _list.groups.map((g) => g.comp).toSet();
    final others = [
      for (final comp in _list.app.comps())
        if (!there.contains(comp.$1)) comp,
    ];
    return SizedBox(
      height: _headHeight,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6),
        child: Row(children: [
          add('export-add-file', l10n.exportAlsoAdd,
              (context) => _addFile(context, front)),
          if (others.isNotEmpty)
            add(
                'export-add-comp',
                l10n.exportPickAdd,
                (context) => _menu(
                    context,
                    (close) => _comps(close, others,
                        (comp) => _session.addComp(_list, comp)))),
        ]),
      ),
    );
  }

  void _addFile(BuildContext context, ExportGroup front) {
    final comp = front.comp;
    final buses = ExportGroup.busesOf(comp).length;
    final captions = comp.hasCaptions();
    final presets = exportPresetList(comp: comp);
    String? lacks(_Kind kind) => switch (kind.codec) {
          'wav_stems' when buses == 0 => l10n.exportNoBuses,
          'srt' when !captions => l10n.exportNoCaptions,
          _ => presets.reason(kind.preset),
        };
    BareDropdown<_Kind>(
      value: (preset: null, codec: null),
      options: [
        for (final preset in presets) (preset: preset.name, codec: null),
        for (final codec in const ['png_still', 'wav_stems', 'srt'])
          (preset: null, codec: codec),
      ],
      label: (kind) => switch (kind.codec) {
        'png_still' => l10n.exportStillAtPlayhead,
        'wav_stems' => l10n.exportStemsFile,
        'srt' => l10n.exportCaptions,
        _ => kind.preset!,
      },
      group: (kind) => presets.heading(kind.preset),
      section: (kind) => kind.preset != null,
      aside: (kind) =>
          lacks(kind) ??
          switch (kind.codec) {
            'png_still' => 'PNG',
            'wav_stems' => l10n.templateRowsFiles(buses),
            'srt' => 'SRT',
            _ => presets.beside(kind.preset),
          },
      words: (kind) => switch (kind.codec) {
        'png_still' => 'png image frame',
        'wav_stems' => 'wav audio',
        'srt' => 'srt subtitles',
        _ => presets.words(kind.preset),
      },
      disabledReason: lacks,
      onChanged: (kind) {
        final next = ExportFile(
          preset: kind.preset,
          codec: kind.codec,
          at: kind.codec == 'png_still' ? widget.ui.playheadFrame.value : null,
        );
        if (kind.preset case final name?) {
          final made = exportPresetGet(name: name, comp: comp);
          if (made != null) {
            next.name = _list.nameFor(exportEnding(made.codec));
          }
        }
        _session.beside.value = null;
        _list.add(next);
      },
    ).open(context);
  }
}
