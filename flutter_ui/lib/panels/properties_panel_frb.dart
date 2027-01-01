import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/copies.dart' show shownClipName, shownLayerName;
import '../state/dock.dart';
import '../state/effect_target.dart' show StackGraphReference;
import '../state/layer_bounds.dart' show meshKindOf;
import '../state/timeline_columns.dart';
import '../widgets/controls.dart';
import '../widgets/outlived.dart';
import '../widgets/share_marks.dart';
import 'artwork_target.dart';
import 'clip_artwork_binding.dart';
import 'clip_artwork_controls.dart';
import 'copy_card_frb.dart';
import 'effect_controls_panel_frb.dart' show AtPlayhead, TransformCard;
import 'effect_param_row_frb.dart' show EffectStackEditor;
import 'flow_rows_frb.dart';
import 'fx_key_strip.dart';
import 'fx_section.dart';
import 'layer_fold_frb.dart';
import 'model_fold_rows.dart';
import 'placeholder.dart';
import 'shape_entries.dart';
import 'source_rows_frb.dart';
import 'text_property_sections.dart';
import 'text_target.dart' show textTargetHeading;
import 'timeline_extras_frb.dart' show showMenuAt;
import 'timeline_layer_rows_frb.dart';
import 'timeline_mask_rows_frb.dart' show RowButton;
import 'timeline_shape_rows_frb.dart' show globalAddRows;
import 'package:lumit_flutter/state/group_clock.dart';

const int _shapesShownOpen = 4;
const double _foldRowNudge = 6;

bool hasAuthoredProperties(BridgeLayerInfo info) =>
    info.textSource != null || info.kind == BridgeLayerKind.shape ||
    info.kind == BridgeLayerKind.adjustment;

class PropertiesPanelFrb extends StatefulWidget {
  const PropertiesPanelFrb({super.key});

  @override
  State<PropertiesPanelFrb> createState() => _PropertiesPanelFrbState();
}

class _PropertiesPanelFrbState extends State<PropertiesPanelFrb> {
  Map<String, List<int>> _marks = const {};

  Widget get _empty => PlaceholderPanel(
        icon: LumitIcon.anchorPoint,
        title: l10n.panelProperties,
        hint: l10n.effectControlsNoLayer,
      );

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
          child: ListenableBuilder(
            listenable: Listenable.merge([ui.selectedLayer, ui.cutClip, ui.cutClips,
                ui.timelineClipIds, ui.model]),
            builder: (context, _) => comp == null ? _empty : _selection(context, ui, comp),
          ),
        );
      },
    );
  }

  Widget _selection(BuildContext context, LumitUiState ui, CompositionReference comp) {
    final t = ThemeScope.of(context).theme;
    final pick = selectedViewerClip(ui);
    if (pick != null) {
      final target = ui.model.placement(pick.clip.toString());
      if (target != null && target.entry.layer == pick.layer &&
          (target.clip.placementTransform != null || target.clip.artworkLabel != null)) {
        final placement = target.clip;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            textTargetHeading(t, shownClipName(placement)),
            Expanded(
              child: FxKeyStripHost(
                panel: Panel.properties,
                spanStart: placement.startFrame,
                spanFrames: placement.endFrame - placement.startFrame,
                on: comp,
                of: pick,
                child: ClipPropertyList(
                  properties: ClipArtworkControls(
                    comp: comp,
                    row: target.entry,
                    clip: placement,
                    onChanged: ui.model.refresh,
                  ),
                ),
              ),
            ),
          ],
        );
      }
    }
    final layer = ui.selectedLayer.value;
    final entry = layer == null ? null : ui.model.byId(layer.internallayerId);
    if (entry == null) return _empty;
    comp = onClock(comp, layer);
    final info = entry.info;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        textTargetHeading(t, shownLayerName(info)),
        Expanded(
          child: FxKeyStripHost(
            on: comp,
            of: entry.layer.internallayerId,
            panel: Panel.properties,
            spanStart: info.inFrame,
            spanFrames: info.outFrame - info.inFrame < 1 ? 1 : info.outFrame - info.inFrame,
            child: LayerPropertySections(entry: entry, comp: comp, onChanged: ui.model.refresh),
          ),
        ),
      ],
    );
  }
}

class LayerPropertySections extends StatefulWidget {
  final BridgeLayerEntry entry;
  final CompositionReference comp;
  final VoidCallback onChanged;
  final ClipArtworkBinding? artwork;
  final String? effectFilter;
  final BridgeClip? toolsFor;

  const LayerPropertySections({
    super.key,
    required this.entry,
    required this.comp,
    required this.onChanged,
    this.artwork,
    this.effectFilter,
    this.toolsFor,
  });

  @override
  State<LayerPropertySections> createState() => _LayerPropertySectionsState();
}

class _LayerPropertySectionsState extends State<LayerPropertySections>
    with Outlived {
  late final LumitUiState _ui =
      Provider.of<LumitUiState>(context, listen: false);
  late final Set<String> _shut = _ui.folds.effectsShut;
  late final Map<String, bool> _groupOpen = _ui.folds.paramGroupsOpen;

  final Set<String> _flipped = {};
  final EffectStackEditor _copy = EffectStackEditor();

  bool _isOpen(String card) => !_shut.contains('properties/$card');
  void _toggle(String card) => setState(() {
        if (!_shut.remove('properties/$card')) _shut.add('properties/$card');
      });

  void _flip(String path) => setState(() {
    final key = widget.artwork?.placement.propertyPath(path) ?? path;
    if (!_flipped.remove(key)) _flipped.add(key);
  });

  @override
  void dispose() {
    _copy.clear();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ui = _ui;
    final entry = widget.entry;
    final info = entry.info;
    final comp = widget.comp;
    final layer = entry.layer;
    final artwork = widget.artwork;
    final filter = widget.effectFilter;
    final showProperties = filter == null ||
        filter.isEmpty && ui.workspace.interface.transformInEffectControls;
    final showTransform = showProperties || filter.isNotEmpty;
    final id = layer.internallayerId;
    final playhead = artwork == null ? ui.playheadFrame.value : 0;
    final ValueChanged<int> seek = artwork?.seek ?? ui.scrubTo;
    final fold = _foldCards(context, ui, comp, entry, playhead, seek);
    if (widget.toolsFor != null) {
      return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: fold.values.toList());
    }
    List<Widget> cards(List<String> names) => [
          for (final name in names)
            if (fold[name] case final card?) card,
        ];
    final text = filter == null || filter.isEmpty
        ? textPropertySections(
            layer: layer,
            comp: comp,
            playheadFrame: playhead,
            onSeek: seek,
            onChanged: widget.onChanged,
            isOpen: _isOpen,
            toggle: _toggle,
            showFormatting: info.textSource != null && (showProperties || info.captionRow),
            solid: meshKindOf(info) == BridgeLayerKind.model,
            scope: id.toString(),
            artwork: artwork,
          )
        : null;
    final sections = <Widget>[
      if (showTransform) TransformCard(
        key: ValueKey<String>('tf-card-$id'),
        layer: layer,
        artwork: artwork,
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
        onChanged: widget.onChanged,
        open: _isOpen('transform'),
        onToggle: () => _toggle('transform'),
        ownColour: info.textSource == null || (filter ?? '').isNotEmpty,
        filter: filter ?? '',
      ),
      if (showProperties) ...[
      if ((info.copy, info.graphInputs)
          case (final copy?, final rows?) when artwork == null)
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
          onChanged: widget.onChanged,
        ),
      ...cards(const ['inputs']),
      SourceRowsFrb(
        key: ValueKey<String>('src-card-$id'),
        info: info,
        layer: layer,
        onChanged: widget.onChanged,
        comp: comp,
        open: _isOpen('source'),
        onToggle: () => _toggle('source'),
        size: false,
        artwork: artwork,
      ),
      ...cards(const ['contents']),
      ...cards(const ['retime']),
      if (artwork == null) AtPlayhead(
        builder: (context, at) => FlowRowsFrb(
          key: ValueKey<String>('flow-card-$id'),
          info: info,
          layer: layer,
          onChanged: widget.onChanged,
          comp: comp,
          playheadFrame: at,
          onSeek: seek,
          open: _isOpen('flow'),
          onToggle: () => _toggle('flow'),
        ),
      ),
      ],
      ...?text?.formatting,
    ];
    final following = <Widget>[
      if (showProperties) ...cards(const [
        'animation',
        'parts',
        'materials',
        'masks',
        'paint',
        'puppet',
        'tracking',
        'audio',
      ]),
    ];
    final locked = info.switches.locked;
    if (artwork != null) {
      return ReadOnlyRows(
        locked: locked,
        child: SliverMainAxisGroup(slivers: [
          if (sections.isNotEmpty) SliverList.list(children: sections),
          if (text != null) text.animators,
          if (following.isNotEmpty) SliverList.list(children: following),
        ]),
      );
    }
    if (text != null) sections.add(text.animators);
    sections.addAll(following);
    return ReadOnlyRows(
      locked: locked,
      child: filter == null
          ? ListView(padding: const EdgeInsets.symmetric(vertical: 4), children: sections)
          : Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: sections),
    );
  }

  Map<String, Widget> _foldCards(
      BuildContext context,
      LumitUiState ui,
      CompositionReference comp,
      BridgeLayerEntry entry,
      int playhead,
      ValueChanged<int> seek) {
    final artwork = widget.artwork;
    final clip = widget.toolsFor;
    final layer = clip == null ? entry.layer : entry.layer.forGraph(clip.id);
    final info = entry.info;
    final id = clip == null ? layer.internallayerId.toString() : clipFoldPrefix(clip.id);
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
      trackingPath(id): 'tracking',
    };
    final starts = {
      for (final group in groups.entries)
        if (_isOpen(group.value)) group.key,
      if (info.shapeContents.length <= _shapesShownOpen)
        for (final e in info.shapeContents) '$contents/${shapeEntryId(e)}',
    };
    final flipped = artwork == null
        ? _flipped
        : _flipped.map(artwork.placement.layerPath).toSet();
    final open = {...starts.difference(flipped), ...flipped.difference(starts)};
    final tools = clip?.placementTransform;
    final rows = tools != null
        ? pictureToolRows(id, open, tools.masks, tools.paint, tools.puppet, clip: clip!.id)
        : layerFoldRows(
      entry: entry,
      open: open,
      artworkContents: artwork != null,
      hasAudio: artwork == null && ui.model.media.hasAudio(entry),
      busNames: {
        for (final l in ui.model.layers)
          if (l.info.kind == BridgeLayerKind.bus)
            l.layer.internallayerId.toString(): l.info.name,
      },
    );
    final share = ShareRows.maybeOf(context);
    final t = ThemeScope.of(context).theme;

    String local(String path) => artwork?.placement.propertyPath(path) ?? path;
    void pick(String path) {
      if ([masksPath(id), puppetPath(id), paintPath(id), trackingPath(id), contents].any(
          (group) => path == group || path.startsWith('$group/'))) {
        ui.focusPictureProperty(local(path));
      } else {
        ui.touchProperty(local(path));
      }
    }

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
                  artwork: artwork,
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
                  onSelectProperty: pick,
                  onEditProperty: pick,
                  playheadFrame: playhead,
                  onSeek: seek,
                  onToggle: _flip,
                  onChanged: widget.onChanged,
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
        ReadOnlyRows(locked: false, child: FxSection(
          key: ValueKey<String>('$name-card-$id'),
          title: title,
          onSelect: name == 'masks' ? () => pick(path) : null,
          pick: name == 'masks' ? PropertyPick(ui.selectedProperties, local(path)) : null,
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
                      globalAddRows(() => close(null), layer, widget.onChanged, artwork: artwork),
                ),
              ),
          ],
          rows: [for (final each in under) row(each, top)],
        ));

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
