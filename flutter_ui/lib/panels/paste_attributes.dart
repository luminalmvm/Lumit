import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/dialog_frame.dart';
import '../src/rust/api.dart' show BridgeError;
import '../src/rust/api/cut.dart';
import '../src/rust/api/cut/attributes.dart';
import '../src/rust/api/layer.dart';
import '../widgets/controls.dart';

BridgeAttributeTargets _targets(
    LumitUiState ui, List<UuidValue>? clips, List<LayerReference>? layers) {
  final ids =
      clips ?? (layers == null ? ui.selectedCutPlacements : <UuidValue>[]);
  return BridgeAttributeTargets(clips: ids, layers: [
    if (ids.isEmpty)
      for (final layer in layers ?? ui.selectedLayers.value)
        layer.internallayerId
  ]);
}

void captureAttributes(LumitUiState ui,
    {List<UuidValue>? clips, List<LayerReference>? layers}) {
  try {
    ui.clipboard.attributes = ui.selectedComp?.copyAttributes(
        targets: _targets(ui, clips, layers), frame: ui.playheadFrame.value);
  } on BridgeError {
    ui.clipboard.attributes = null;
  }
}

Future<void> pasteAttributes(BuildContext context, LumitUiState ui,
    {bool repeat = false,
    List<UuidValue>? clips,
    List<LayerReference>? layers}) async {
  final app = context.read<LumitState>();
  final comp = ui.selectedComp;
  final source = ui.clipboard.attributes;
  final last = ui.clipboard.lastAttributes;
  if (comp == null || source == null || (repeat && last == null)) {
    app.postNotice(l10n.attrUnavailable);
    return;
  }
  final targets = _targets(ui, clips, layers);
  try {
    final sheet = comp.attributeSheet(source: source, targets: targets);
    if (sheet.rows.isEmpty) {
      app.postNotice(l10n.attrUnavailable);
      return;
    }
    final available = sheet.rows.map((row) => row.key).toSet();
    final reusable = last?.keys.where(available.contains).toList();
    final previous = last == null || reusable == null || reusable.isEmpty
        ? null
        : BridgeAttributeOptions(
            keys: reusable,
            timing: last.timing,
            animation: last.animation,
            mode: last.mode,
            matches: last.matches);
    if (repeat && previous == null) {
      app.postNotice(l10n.attrUnavailable);
      return;
    }
    final options = repeat
        ? previous
        : await showLumitModal<BridgeAttributeOptions>(
            context: context,
            id: 'paste-attributes',
            initialSize: const Size(456, 540),
            minSize: const Size(380, 350),
            builder: (close) => _Attributes(sheet, previous, close));
    if (options == null || ui.selectedComp != comp) return;
    if (!sheet.rows.any((row) => options.keys.contains(row.key))) {
      app.postNotice(l10n.attrUnavailable);
      return;
    }
    if (comp.pasteSelectedAttributes(
        source: source,
        targets: targets,
        revision: sheet.revision,
        options: options)) {
      ui.clipboard.lastAttributes = options;
      app.notifyDocumentChanged();
      ui.model.refresh();
    }
  } on BridgeError {
    ui.reportCut(BridgeCutResult.stale);
  }
}

class _Attributes extends StatefulWidget {
  final BridgeAttributeSheet sheet;
  final BridgeAttributeOptions? last;
  final ValueChanged<BridgeAttributeOptions?> close;
  const _Attributes(this.sheet, this.last, this.close);
  @override
  State<_Attributes> createState() => _AttributesState();
}

String _name(String id) => switch (id) {
      'audio' => l10n.attrAudio,
      'video' => l10n.attrVideo,
      'transform' => l10n.attrTransform,
      'text' => l10n.attrText,
      'masks' => l10n.attrMask,
      'crop' => l10n.attrCrop,
      'anchor' => l10n.attrAnchor,
      'position' => l10n.attrPosition,
      'scale' => l10n.attrScale,
      'rotation' => l10n.attrRotation,
      'opacity' => l10n.attrOpacity,
      'sizing' => l10n.clipPictureSizing,
      'fadeIn' => l10n.attrIn,
      'fadeOut' => l10n.attrOut,
      'retime' => l10n.attrRetime,
      'gain' => l10n.attrGain,
      'volume' => l10n.volume,
      'pan' => l10n.audioPan,
      'blend' => l10n.attrBlend,
      'fx' => l10n.attrFx,
      'style' => l10n.attrStyle,
      'animators' => l10n.attrAnimators,
      'paragraph' => l10n.attrParagraph,
      '*' => l10n.attrFull,
      _ => engineLabel(id)
    };

class _AttributesState extends State<_Attributes> {
  late final picked = <String>{
    for (final row in widget.sheet.rows)
      if (widget.last?.keys.contains(row.key) ??
          (row.modified && row.label != 'retime'))
        row.key
  };
  final expanded = {'transform', 'text'};
  late var mode = widget.last?.mode ?? AttributeMode.append;
  late var timing = widget.last?.timing ?? AttributeTiming.preserve;
  late var animate = widget.last?.animation ?? true;
  late final matches = <String, int>{...?widget.last?.matches};
  bool modified = false;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final visible = widget.sheet.rows.where((row) => !modified || row.modified);
    final groups = <String, List<BridgeAttributeRow>>{};
    for (final row in visible) {
      (groups[row.group] ??= []).add(row);
    }
    bool selected(BridgeAttributeRow r) => picked.contains(r.key);
    final chosen = visible.where(selected).toList();
    void choose(Iterable<BridgeAttributeRow> rows, bool value) => setState(() {
          for (final row in rows) {
            if (value) {
              picked.add(row.key);
            } else {
              picked.remove(row.key);
            }
          }
        });
    String count(BridgeAttributeRow r) => r.count == widget.sheet.total
        ? ''
        : '  ·  ${l10n.attrCount(r.count, widget.sheet.total)}';
    Widget section(String id, List<BridgeAttributeRow> rows) {
      final first = rows.first;
      final fx = id.contains('/fx/');
      final n = rows.where(selected).length;
      final title = fx ? engineLabel(first.section) : _name(id);
      final duplicates =
          fx && mode == AttributeMode.update && first.matches > 1;
      final index = int.tryParse(id.split('/').last) ?? 0;
      final instance = (matches[id] ?? index)
          .clamp(0, first.matches > 0 ? first.matches - 1 : 0);
      final open = expanded.contains(id);
      return Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
        SizedBox(
            height: dialogFoldRow,
            child: Center(
                child: HouseCheckbox(
                    value: n == rows.length,
                    onChanged: (v) => choose(rows, v)))),
        const SizedBox(width: 6),
        Expanded(
            child: dialogFold(t,
                title:
                    '$title${fx && index > 0 ? " (${index + 1})" : ""}${rows.every((r) => r.count == first.count) ? count(first) : ""}',
                open: open,
                onToggle: () => setState(() {
                      if (!expanded.remove(id)) expanded.add(id);
                    }),
                reading: '$n/${rows.length}',
                readingAt: 64,
                rows: [
              if (duplicates)
                dialogRow(
                    t,
                    l10n.attrMatch,
                    dialogDropdown<int>(t,
                        id: id,
                        value: instance,
                        options: List.generate(first.matches, (i) => i),
                        label: (v) => l10n.attrInstance(v + 1),
                        onChanged: (v) => setState(() => matches[id] = v)),
                    labelColumn: 140),
              for (final r in rows)
                Padding(
                    padding: const EdgeInsets.only(left: 18, top: 4, bottom: 4),
                    child: Row(children: [
                      Expanded(
                          child: HouseCheckbox(
                              value: selected(r),
                              onChanged: (v) => choose([r], v),
                              label:
                                  '${_name(r.label)}${rows.every((r) => r.count == first.count) ? "" : count(r)}'))
                    ]))
            ]))
      ]);
    }

    final hasAnimation = chosen.any((r) => r.animated);
    final hasEffects = chosen.any((r) => r.group.contains('/fx/'));
    return DialogFrame(children: [
      dialogTitleBar(t,
          title: l10n.cutPasteAttributes,
          onClose: () => widget.close(null),
          keyPrefix: 'attributes'),
      Padding(
          padding: const EdgeInsets.symmetric(
              horizontal: dialogPadding, vertical: 6),
          child: Row(children: [
            HouseCheckbox(
                value: modified,
                label: l10n.attrModified,
                onChanged: (v) => setState(() => modified = v)),
            const Spacer(),
            for (final v in [true, false])
              HouseButton(
                  small: true,
                  frameless: true,
                  onPressed: () => choose(visible, v),
                  child: Text(v ? l10n.attrAll : l10n.attrNone))
          ])),
      Expanded(
          child: ListView(
              padding: const EdgeInsets.symmetric(horizontal: dialogPadding),
              children: [
            if (groups.isEmpty) Center(child: Text(l10n.attrEmpty)),
            for (final group in groups.entries) section(group.key, group.value)
          ])),
      Padding(
          padding: const EdgeInsets.symmetric(
              horizontal: dialogPadding, vertical: 8),
          child: Column(children: [
            if (hasEffects)
              dialogRow(
                  t,
                  l10n.attrStack,
                  dialogDropdown<AttributeMode>(t,
                      id: 'attributes-stack',
                      value: mode,
                      options: AttributeMode.values,
                      label: (v) => switch (v) {
                            AttributeMode.append => l10n.attrAppend,
                            AttributeMode.update => l10n.attrUpdate,
                            AttributeMode.replace => l10n.attrReplace
                          },
                      onChanged: (v) => setState(() => mode = v)),
                  labelColumn: 140),
            if (hasAnimation)
              dialogRow(
                  t,
                  '',
                  HouseCheckbox(
                      label: l10n.attrInclude,
                      value: animate,
                      onChanged: (v) => setState(() => animate = v)),
                  labelColumn: 0),
            if (hasAnimation && animate)
              dialogRow(
                  t,
                  l10n.attrTiming,
                  dialogDropdown<AttributeTiming>(t,
                      id: 'attributes-timing',
                      value: timing,
                      options: AttributeTiming.values,
                      label: (v) => switch (v) {
                            AttributeTiming.preserve => l10n.attrPreserve,
                            AttributeTiming.fit => l10n.attrFit,
                            AttributeTiming.end => l10n.attrEnd
                          },
                      onChanged: (v) => setState(() => timing = v)),
                  labelColumn: 140)
          ])),
      dialogFooter(t, keyPrefix: 'attributes', actions: [
        dialogPlainAction(t,
            key: const ValueKey('attributes-cancel'),
            label: l10n.cancel,
            onPressed: () => widget.close(null)),
        dialogFilledAction(t,
            key: const ValueKey('attributes-paste'),
            label: l10n.menuPaste,
            onPressed: chosen.isEmpty
                ? null
                : () => widget.close(BridgeAttributeOptions(
                    keys: chosen.map((r) => r.key).toList(),
                    timing: timing,
                    animation: animate,
                    mode: mode,
                    matches: matches)))
      ])
    ]);
  }
}
