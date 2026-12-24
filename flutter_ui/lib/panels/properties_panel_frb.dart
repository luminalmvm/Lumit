import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/copies.dart' show shownLayerName;
import '../state/dock.dart';
import '../state/layer_bounds.dart' show meshKindOf;
import '../state/source_asks.dart';
import '../state/timeline_columns.dart';
import '../widgets/controls.dart';
import '../widgets/share_marks.dart';
import 'copy_card_frb.dart';
import 'effect_controls_panel_frb.dart' show AtPlayhead, TransformCard;
import 'effect_param_row_frb.dart' show EffectStackEditor;
import 'flow_rows_frb.dart';
import 'fx_key_strip.dart';
import 'fx_section.dart';
import 'layer_fold_frb.dart';
import 'model_fold_rows.dart';
import 'paragraph_panel_frb.dart';
import 'placeholder.dart';
import 'shape_entries.dart';
import 'source_rows_frb.dart';
import 'text_animator_rows_frb.dart';
import 'text_panel_frb.dart';
import 'text_target.dart' show textTargetHeading;
import 'timeline_extras_frb.dart' show showMenuAt;
import 'timeline_layer_rows_frb.dart';
import 'timeline_mask_rows_frb.dart' show RowButton;
import 'timeline_shape_rows_frb.dart' show globalAddRows;
import 'package:lumit_flutter/state/group_clock.dart';

const int _shapesShownOpen = 4;
const double _foldRowNudge = 6;

class PropertiesPanelFrb extends StatefulWidget {
  const PropertiesPanelFrb({super.key});

  @override
  State<PropertiesPanelFrb> createState() => _PropertiesPanelFrbState();
}

class _PropertiesPanelFrbState extends State<PropertiesPanelFrb> {
  late final LumitUiState _ui =
      Provider.of<LumitUiState>(context, listen: false);
  late final Set<String> _shut = _ui.folds.effectsShut;
  late final Map<String, bool> _groupOpen = _ui.folds.paramGroupsOpen;

  final Set<String> _flipped = {};
  final Map<String, bool> _sounds = {};
  final SourceAsks _asks = SourceAsks();
  final EffectStackEditor _copy = EffectStackEditor();
  Map<String, List<int>> _marks = const {};

  bool _isOpen(String card) => !_shut.contains('properties/$card');
  void _toggle(String card) => setState(() {
        if (!_shut.remove('properties/$card')) _shut.add('properties/$card');
      });

  void _flip(String path) => setState(() {
        if (!_flipped.remove(path)) _flipped.add(path);
      });

  @override
  void dispose() {
    _copy.clear();
    super.dispose();
  }

  Widget get _empty => PlaceholderPanel(
        icon: LumitIcon.anchorPoint,
        title: l10n.panelProperties,
        hint: l10n.effectControlsNoLayer,
      );

  bool _hasSound(BridgeLayerEntry entry) {
    final kind = entry.info.kind;
    if (kind == BridgeLayerKind.audio || kind == BridgeLayerKind.bus) {
      return true;
    }
    final id = entry.layer.internallayerId.toString();
    if (_asks.due(context, entry, settled: _sounds[id] ?? false)) {
      entry.layer.hasAudio().then((has) {
        if (mounted && has != (_sounds[id] ?? false)) {
          setState(() => _sounds[id] = has);
        }
      }).catchError((Object _) {});
    }
    return _sounds[id] ?? false;
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    final comp = ui.selectedComp;
    final share = Provider.of<LumitState>(context, listen: false).share;
    return ListenableBuilder(
      listenable: share.roster,
      builder: (context, _) {
        final marks = share.inHand(comp);
        if (marks.length != _marks.length ||
            !marks.entries.every((e) => listEquals(e.value, _marks[e.key]))) {
          _marks = marks;
        }
        return ShareRows(
          marks: _marks,
          onTouch: share.active ? ui.touchProperty : null,
          child: ValueListenableBuilder<LayerReference?>(
            valueListenable: ui.selectedLayer,
            builder: (context, layer, _) => comp == null || layer == null
                ? _empty
                : ListenableBuilder(
                    listenable: ui.model,
                    builder: (context, _) => _rows(context, ui, comp, layer),
                  ),
          ),
        );
      },
    );
  }

  Widget _rows(BuildContext context, LumitUiState ui, CompositionReference comp,
      LayerReference layer) {
    final entry = ui.model.byId(layer.internallayerId);
    if (entry == null) return _empty;
    comp = onClock(comp, layer);
    final info = entry.info;
    final t = ThemeScope.of(context).theme;
    final id = layer.internallayerId;
    final playhead = ui.playheadFrame.value;
    void seek(int frame) => ui.playheadFrame.value = frame;
    final fold = _foldCards(context, ui, comp, entry, playhead, seek);
    List<Widget> cards(List<String> names) => [
          for (final name in names)
            if (fold[name] case final card?) card,
        ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        textTargetHeading(t, shownLayerName(info)),
        Expanded(
          child: FxKeyStripHost(
            on: comp,
            of: id,
            panel: Panel.properties,
            spanStart: info.inFrame,
            spanFrames: info.outFrame - info.inFrame < 1
                ? 1
                : info.outFrame - info.inFrame,
            child: ListView(
              padding: const EdgeInsets.symmetric(vertical: 4),
              children: [
                TransformCard(
                  key: ValueKey<String>('tf-card-$id'),
                  layer: layer,
                  comp: comp,
                  transform: info.transform,
                  axisModes: info.axisModes,
                  threeD: info.switches.threeD ||
                      info.kind == BridgeLayerKind.camera,
                  kind: meshKindOf(info),
                  twoNode: info.camera?.twoNode ?? false,
                  light: info.light,
                  acceptsLights: info.switches.acceptsLights,
                  material: info.material,
                  corrected: info.trackCorrected,
                  playheadFrame: playhead,
                  onSeek: seek,
                  onChanged: ui.model.refresh,
                  open: _isOpen('transform'),
                  onToggle: () => _toggle('transform'),
                ),
                if ((info.copy, info.graphInputs)
                    case (final copy?, final rows?))
                  CopyCardFrb(
                    key: ValueKey<String>('copy-card-$id'),
                    targets: [
                      CopyTarget(layer: layer, copy: copy, rows: rows),
                    ],
                    comp: comp,
                    editor: _copy,
                    open: _isOpen('copy'),
                    onToggle: () => _toggle('copy'),
                    isGroupOpen: (path, shut) => _groupOpen[path] ?? !shut,
                    onToggleGroup: (path, shut) => setState(
                        () => _groupOpen[path] = !(_groupOpen[path] ?? !shut)),
                    allLayers: ui.model.layers,
                    playheadFrame: playhead,
                    onSeek: seek,
                    onLive: (effect, param, value) => setState(() => _copy.live(
                        comp, layer, effect, param, value,
                        frame: ui.playheadFrame.value, scale: ui.viewerScale)),
                    onChanged: ui.model.refresh,
                  ),
                ...cards(const ['inputs']),
                SourceRowsFrb(
                  key: ValueKey<String>('src-card-$id'),
                  info: info,
                  layer: layer,
                  onChanged: ui.model.refresh,
                  comp: comp,
                  open: _isOpen('source'),
                  onToggle: () => _toggle('source'),
                  sizeAndFill: false,
                ),
                ...cards(const ['contents']),
                if (info.kind == BridgeLayerKind.text) ...[
                  TextPanelFrb(
                    section: (rows) => FxSection(
                      title: l10n.panelText,
                      scope: '$id/text',
                      open: _isOpen('text'),
                      onToggle: () => _toggle('text'),
                      rows: rows,
                    ),
                  ),
                  ParagraphPanelFrb(
                    section: (rows) => FxSection(
                      title: l10n.panelParagraph,
                      scope: '$id/paragraph',
                      open: _isOpen('paragraph'),
                      onToggle: () => _toggle('paragraph'),
                      rows: rows,
                    ),
                  ),
                ],
                ...cards(const ['retime']),
                AtPlayhead(
                  builder: (context, at) => FlowRowsFrb(
                    key: ValueKey<String>('flow-card-$id'),
                    layer: layer,
                    onChanged: ui.model.refresh,
                    comp: comp,
                    playheadFrame: at,
                    onSeek: seek,
                    open: _isOpen('flow'),
                    onToggle: () => _toggle('flow'),
                  ),
                ),
                TextAnimatorRowsFrb(
                  key: ValueKey<String>('anim-card-$id'),
                  layer: layer,
                  solid: meshKindOf(info) == BridgeLayerKind.model,
                  onChanged: ui.model.refresh,
                  comp: comp,
                  playheadFrame: playhead,
                  onSeek: seek,
                  open: _isOpen('animators'),
                  onToggle: () => _toggle('animators'),
                  renameScope: 'properties',
                ),
                ...cards(const [
                  'animation',
                  'parts',
                  'materials',
                  'masks',
                  'paint',
                  'puppet',
                  'audio',
                ]),
              ],
            ),
          ),
        ),
      ],
    );
  }

  Map<String, Widget> _foldCards(
      BuildContext context,
      LumitUiState ui,
      CompositionReference comp,
      BridgeLayerEntry entry,
      int playhead,
      ValueChanged<int> seek) {
    final layer = entry.layer;
    final info = entry.info;
    final id = layer.internallayerId.toString();
    final contents = contentsPath(id);
    final groups = {
      modelAnimationPath(id): 'animation',
      modelPartsPath(id): 'parts',
      if (info.copy == null) inputsPath(id): 'inputs',
      contents: 'contents',
      masksPath(id): 'masks',
      paintPath(id): 'paint',
      puppetPath(id): 'puppet',
      materialsPath(id): 'materials',
      audioPath(id): 'audio',
    };
    final starts = {
      for (final group in groups.entries)
        if (_isOpen(group.value)) group.key,
      if (info.shapeContents.length <= _shapesShownOpen)
        for (final e in info.shapeContents) '$contents/${shapeEntryId(e)}',
    };
    final rows = layerFoldRows(
      entry: entry,
      open: {
        ...starts.difference(_flipped),
        ..._flipped.difference(starts),
      },
      hasAudio: _hasSound(entry),
      volumeDb: info.volumeDb,
      busNames: {
        for (final l in ui.model.layers)
          if (l.info.kind == BridgeLayerKind.bus)
            l.layer.internallayerId.toString(): l.info.name,
      },
    );
    final share = ShareRows.maybeOf(context);
    final t = ThemeScope.of(context).theme;

    Widget row(LayerFoldRow row, int top) {
      final path = foldRowPath(id, row);
      return LayoutBuilder(
        key: ValueKey<String>('props-row-$path'),
        builder: (context, box) {
          final strip = FxKeyStripScope.widthOf(context);
          final width = box.maxWidth - strip;
          final values = width -
              outlineRowTrailing -
              switchCellWidth -
              fxKeyColumnWidth -
              10 -
              fxLabelWidthFor(width);
          if (values < 0) return SizedBox(height: fxRowHeight(t));
          return SizedBox(
            height: fxRowHeight(t),
            child: Stack(clipBehavior: Clip.none, children: [
              PositionedDirectional(
                start: -_foldRowNudge,
                end: strip,
                top: 0,
                bottom: 0,
                child: FoldRow(
                  comp: comp,
                  layer: layer,
                  row: row,
                  valueColumn: ValueColumn(values, switchCellWidth),
                  timingsColumn: const ValueColumn(0, 0),
                  baseIndent: -8.0 - (top - 1) * 12,
                  eyeX: width +
                      _foldRowNudge -
                      outlineRowTrailing -
                      switchCellWidth,
                  path: path,
                  others: share?.marks[path] ?? const [],
                  selectedProperties: const [],
                  graphColours: const {},
                  onSelectProperty: ui.touchProperty,
                  onEditProperty: ui.touchProperty,
                  playheadFrame: playhead,
                  onSeek: seek,
                  onToggle: _flip,
                  onChanged: ui.model.refresh,
                  locked: info.switches.locked,
                ),
              ),
            ]),
          );
        },
      );
    }

    Widget card(String name, String title, String path,
            List<LayerFoldRow> under, int top) =>
        FxSection(
          key: ValueKey<String>('$name-card-$id'),
          title: title,
          open: _isOpen(name),
          onToggle: () => _toggle(name),
          theirs: share == null || !share.active ? const [] : share.under(path),
          actions: [
            if (name == 'contents' && !info.switches.locked)
              RowButton(
                key: const ValueKey<String>('props-shape-add'),
                label: l10n.shapeGlobalAdd,
                arrow: true,
                onTap: (at) => showMenuAt<void>(
                  context: context,
                  position: at,
                  width: 150,
                  rows: (close) =>
                      globalAddRows(() => close(null), layer, ui.model.refresh),
                ),
              ),
          ],
          rows: [for (final each in under) row(each, top)],
        );

    final out = <String, Widget>{};
    for (var i = 0; i < rows.length; i++) {
      final head = rows[i];
      if (head.depth != 1) continue;
      if (head is FoldRetimeRow) {
        out['retime'] = card('retime', l10n.retime, retimePath(id), [head], 1);
        continue;
      }
      final name = head is FoldGroupRow ? groups[head.path] : null;
      if (name == null) continue;
      final under = [
        for (var j = i + 1; j < rows.length && rows[j].depth > 1; j++)
          if (rows[j] is! FoldExpressionRow &&
              !foldRowPath(id, rows[j]).startsWith(waveformPath(id)))
            rows[j],
      ];
      out[name] = card(name, (head as FoldGroupRow).label, head.path, under, 2);
    }
    return out;
  }
}
