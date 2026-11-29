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
import '../widgets/controls.dart';
import 'effect_controls_panel_frb.dart' show AtPlayhead, TransformCard;
import 'flow_rows_frb.dart';
import 'fx_key_strip.dart';
import 'fx_section.dart';
import 'paragraph_panel_frb.dart';
import 'placeholder.dart';
import 'source_rows_frb.dart';
import 'text_animator_rows_frb.dart';
import 'text_panel_frb.dart';
import 'text_target.dart' show textTargetHeading;

class PropertiesPanelFrb extends StatefulWidget {
  const PropertiesPanelFrb({super.key});

  @override
  State<PropertiesPanelFrb> createState() => _PropertiesPanelFrbState();
}

class _PropertiesPanelFrbState extends State<PropertiesPanelFrb> {
  late final Set<String> _shut =
      Provider.of<LumitUiState>(context, listen: false).folds.effectsShut;

  bool _isOpen(String card) => !_shut.contains('properties/$card');
  void _toggle(String card) => setState(() {
        if (!_shut.remove('properties/$card')) _shut.add('properties/$card');
      });

  Widget get _empty => PlaceholderPanel(
        icon: LumitIcon.anchorPoint,
        title: l10n.panelProperties,
        hint: l10n.effectControlsNoLayer,
      );

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    final comp = ui.selectedComp;
    return ValueListenableBuilder<LayerReference?>(
      valueListenable: ui.selectedLayer,
      builder: (context, layer, _) => comp == null || layer == null
          ? _empty
          : ListenableBuilder(
              listenable: ui.model,
              builder: (context, _) => _rows(context, ui, comp, layer),
            ),
    );
  }

  Widget _rows(BuildContext context, LumitUiState ui,
      CompositionReference comp, LayerReference layer) {
    final entry = ui.model.byId(layer.internallayerId);
    if (entry == null) return _empty;
    final info = entry.info;
    final t = ThemeScope.of(context).theme;
    final id = layer.internallayerId;
    final playhead = ui.playheadFrame.value;
    void seek(int frame) => ui.playheadFrame.value = frame;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        textTargetHeading(t, shownLayerName(info)),
        Expanded(
          child: FxKeyStripHost(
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
                SourceRowsFrb(
                  key: ValueKey<String>('src-card-$id'),
                  layer: layer,
                  onChanged: ui.model.refresh,
                  comp: comp,
                  open: _isOpen('source'),
                  onToggle: () => _toggle('source'),
                  sizeAndFill: false,
                ),
                if (info.kind == BridgeLayerKind.text) ...[
                  TextPanelFrb(
                    section: (rows) => FxSection(
                      title: l10n.panelText,
                      open: _isOpen('text'),
                      onToggle: () => _toggle('text'),
                      rows: rows,
                    ),
                  ),
                  ParagraphPanelFrb(
                    section: (rows) => FxSection(
                      title: l10n.panelParagraph,
                      open: _isOpen('paragraph'),
                      onToggle: () => _toggle('paragraph'),
                      rows: rows,
                    ),
                  ),
                ],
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
              ],
            ),
          ),
        ),
      ],
    );
  }
}
