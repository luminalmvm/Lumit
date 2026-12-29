// Layer ▸ Layer settings… (on the shared dialogue pattern).
//
// In plain terms: what a layer *is*, as opposed to what it is doing. Its name,
// and — on a Solid, the one kind whose picture Lumit makes rather than reads —
// the size and the colour of that picture.
//
// After Effects calls the same command Solid Settings on a solid and Layer
// Settings elsewhere; one row is enough for both, because the extra fields
// simply are not there on a kind that has no picture of its own to describe. A
// footage layer's size belongs to its file, and a text layer's to its words:
// neither is a number this dialogue has any business writing.
//
// It edits **one** layer — the primary selection. Renaming is the standing
// exception to "an action runs on all of them", and every other field here is
// that layer's own identity too.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/state/app_state.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeScalar;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/solid.dart';
import 'package:provider/provider.dart';

import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../panels/layer_fold_frb.dart' show asOneUndoStep;
import '../panels/palette_use.dart' show giveMovingFill, movingFillAt;
import '../state/staged_edit.dart';
import '../state/ui_state.dart' show LumitUiState;
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';

/// Show the layer's settings. Completes with whether anything was applied, so
/// the caller can redraw only when there is something to redraw.
Future<bool> showLayerSettingsFrb({
  required BuildContext context,
  required LayerReference layer,
}) async {
  // Read once, before the dialogue is built: a modal that asked the engine on
  // every rebuild would be a bridge call per keystroke.
  final name = layer.getName();
  SolidReference? solid;
  BridgeSolidDef? definition;
  var sharedBy = 1;
  try {
    if (layer.getSourceItem() case ItemReference_Solid(:final field0)) {
      solid = field0;
      definition = field0.getDefinition();
      sharedBy = layer.solidLayerCount();
    }
  } catch (_) {
    // A layer whose source has gone is still a layer with a name.
  }

  final project = Provider.of<LumitState>(context, listen: false).project;
  final ui = Provider.of<LumitUiState>(context, listen: false);
  final still = definition;
  final now = still == null
      ? null
      : movingFillAt(ui, layer, ui.playheadFrame.value);
  final moving = still == null || now == null
      ? null
      : BridgeColourRgba(r: now.r, g: now.g, b: now.b, a: still.colour.a);
  if (still != null && moving != null) {
    definition = BridgeSolidDef(
        name: still.name,
        colour: moving,
        width: still.width,
        height: still.height);
  }
  final staged = StagedEdit();
  void preview(BridgeColourRgba colour, bool all) {
    final def = definition;
    if (def == null) return;
    if (moving != null) {
      staged.tick(
          project,
          () => giveMovingFill(
              ui, [layer], PickedColour(colour.r, colour.g, colour.b)));
      return;
    }
    staged.tick(
        project,
        () => layer.setSolidSettings(
            definition: BridgeSolidDef(
                name: def.name,
                colour: colour,
                width: def.width,
                height: def.height),
            allLayers: all));
  }

  final applied = await showLumitModal<bool>(
    context: context,
    id: 'layer-settings',
    // Undimmed, so the Viewer behind stays true to pick a colour from with
    // the colour picker's eyedropper.
    dimBackground: solid == null,
    builder: (close) => _LayerSettingsBody(
      name: name,
      definition: definition,
      sharedBy: sharedBy,
      onPreview: solid == null ? null : preview,
      onConfirm: (wanted, def, all) {
        staged.cancel();
        try {
          asOneUndoStep(project, () {
            if (wanted.isNotEmpty && wanted != name) {
              layer.rename(name: wanted);
            }
            if (solid != null && def != null && def != definition) {
              layer.setSolidSettings(
                  definition: moving == null || still == null
                      ? def
                      : BridgeSolidDef(
                          name: def.name,
                          colour: still.colour,
                          width: def.width,
                          height: def.height),
                  allLayers: all);
              if (moving != null && def.colour != moving) {
                giveMovingFill(ui, [layer],
                    PickedColour(def.colour.r, def.colour.g, def.colour.b));
              }
            }
          });
        } catch (_) {
          // The layer went away while the dialogue was open. Nothing to say
          // that the shell will not already be saying.
        }
        close(true);
      },
      onCancel: () => close(false),
    ),
  );
  if (applied != true) staged.cancel();
  return applied ?? false;
}

/// The colour the last new solid was made in, so the next one starts there,
/// as After Effects does.
BridgeColourRgba _lastColour = const BridgeColourRgba(r: 1, g: 1, b: 1, a: 1);

Future<BridgeSolidDef?> chooseSolidFrb(
    BuildContext context, CompositionReference comp) async {
  final size = comp.getSettings();
  final suggested = _solidName(comp, _lastColour);
  final picked = await showLumitModal<(String, BridgeSolidDef?)>(
    context: context,
    id: 'layer-settings',
    // Undimmed, so the Viewer behind stays true to pick the solid's colour
    // from with the colour picker's eyedropper.
    dimBackground: false,
    builder: (close) => _LayerSettingsBody(
      name: suggested,
      suggest: (colour) => _solidName(comp, colour),
      fresh: true,
      definition: BridgeSolidDef(
          name: '',
          colour: _lastColour,
          width: size.width,
          height: size.height),
      onConfirm: (name, def, _) => close((name, def)),
      onCancel: () => close(null),
    ),
  );
  final def = picked?.$2;
  if (picked == null || def == null) return null;
  _lastColour = def.colour;
  return BridgeSolidDef(
      name: picked.$1.isEmpty ? _solidName(comp, def.colour) : picked.$1,
      colour: def.colour, width: def.width, height: def.height);
}

Future<LayerReference?> newSolidFrb({
  required BuildContext context,
  required CompositionReference comp,
  int? row,
  void Function(LayerReference layer)? place,
  VoidCallback? onDone,
}) async {
  final project = context.read<LumitState>().project;
  final definition = await chooseSolidFrb(context, comp);
  if (!context.mounted || definition == null) return null;
  LayerReference? result;
  asOneUndoStep(project, () {
    final layer = result = comp.addSolidLayer(row: row);
    if (definition.name != layer.getName()) layer.rename(name: definition.name);
    if (layer.getSourceItem() case ItemReference_Solid(:final field0)) {
      field0.setDefinition(definition: definition);
      layer.setTransforms(props: const [
        BridgeTransformProp.anchorX,
        BridgeTransformProp.anchorY,
      ], values: [
        BridgeScalar.static_(definition.width / 2),
        BridgeScalar.static_(definition.height / 2),
      ]);
    }
    place?.call(layer);
  });
  onDone?.call();
  return result;
}

String _solidName(CompositionReference comp, BridgeColourRgba colour) =>
    comp.freeLayerName(name: engineLabel(solidColourName(colour: colour)));

class _LayerSettingsBody extends StatefulWidget {
  final String name;
  final BridgeSolidDef? definition;
  final void Function(String, BridgeSolidDef?, bool) onConfirm;
  final VoidCallback onCancel;
  final void Function(BridgeColourRgba colour, bool all)? onPreview;

  /// How many layers use this solid. Above one, the window asks whether the
  /// change is for this layer alone or for all of them.
  final int sharedBy;

  final bool fresh;

  /// The name New solid suggests for a colour, which the field follows until
  /// it is typed over. Null for a solid that has a name already.
  final String Function(BridgeColourRgba colour)? suggest;

  const _LayerSettingsBody({
    required this.name,
    required this.definition,
    required this.onConfirm,
    required this.onCancel,
    this.onPreview,
    this.sharedBy = 1,
    this.fresh = false,
    this.suggest,
  });

  @override
  State<_LayerSettingsBody> createState() => _LayerSettingsBodyState();
}

class _LayerSettingsBodyState extends State<_LayerSettingsBody> {
  late final TextEditingController _name =
      TextEditingController(text: widget.name);

  late BridgeColourRgba? _colour = widget.definition?.colour;
  late int _width = widget.definition?.width ?? 0;
  late int _height = widget.definition?.height ?? 0;

  /// Whether the change reaches every layer using the solid.
  bool _all = false;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  void _confirm() {
    final was = widget.definition;
    widget.onConfirm(
      _name.text.trim(),
      was == null || _colour == null
          ? null
          : BridgeSolidDef(
              // The solid item keeps the layer's name: one thing, named once.
              name: _name.text.trim().isEmpty ? was.name : _name.text.trim(),
              colour: _colour!,
              width: _width < 1 ? 1 : _width,
              height: _height < 1 ? 1 : _height,
            ),
      _all,
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final solid = widget.definition != null;
    return dialogEnter(
      onEnter: _confirm,
      child: DialogFrame(
        width: 400,
        // No shadow round a solid's window, so it does not darken the
        // Viewer the eyedropper picks its colour from.
        shadow: !solid,
        children: [
          dialogTitleBar(t,
              title: widget.fresh ? l10n.newSolidTitle : l10n.layerSettingsTitle,
              onClose: widget.onCancel,
              keyPrefix: 'layer-settings'),
          Padding(
            padding: dialogBodyPadding,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _row(
                  t,
                  label: l10n.name,
                  child: HouseTextField(
                    key: const ValueKey('layer-settings-name'),
                    controller: _name,
                    width: double.infinity,
                    autofocus: true,
                    onSubmitted: (_) => _confirm(),
                  ),
                ),
                if (solid) ...[
                  _row(
                    t,
                    label: l10n.sourceSolidSize,
                    child: Row(
                      children: [
                        SizedBox(
                          width: _sizeWell,
                          height: dialogControlHeight,
                          child: DragValueField(
                            key: const ValueKey('layer-settings-width'),
                            value: _width,
                            min: 1,
                            max: 16384,
                            decimals: 0,
                            onChanged: (v) =>
                                setState(() => _width = v.round()),
                          ),
                        ),
                        Padding(
                          padding: const EdgeInsets.symmetric(horizontal: 6),
                          child: Text('×', style: dialogMono(t)),
                        ),
                        SizedBox(
                          width: _sizeWell,
                          height: dialogControlHeight,
                          child: DragValueField(
                            key: const ValueKey('layer-settings-height'),
                            value: _height,
                            min: 1,
                            max: 16384,
                            decimals: 0,
                            onChanged: (v) =>
                                setState(() => _height = v.round()),
                          ),
                        ),
                      ],
                    ),
                  ),
                  _row(
                    t,
                    label: l10n.sourceSolidColour,
                    child: Align(
                      alignment: AlignmentDirectional.centerStart,
                      // A solid's colour is chosen as a **display** colour, so
                      // the picker's channels read 0-255, the same reading the
                      // source card's own swatch opens with: the colour as the
                      // Viewer shows the linear light it is kept in.
                      child: ColourSwatchButton(
                        key: const ValueKey('layer-settings-colour'),
                        linear: true,
                        colour: PickedColour(_colour?.r ?? 0, _colour?.g ?? 0,
                                _colour?.b ?? 0)
                            .clipped,
                        initial: PickedColour(_colour?.r ?? 0, _colour?.g ?? 0,
                            _colour?.b ?? 0),
                        onPicked: (picked) => setState(() {
                          final was = _colour;
                          final now = _colour = BridgeColourRgba(
                              r: picked.r,
                              g: picked.g,
                              b: picked.b,
                              a: _colour?.a ?? 1);
                          if (widget.suggest case final suggest?
                              when was != null && _name.text == suggest(was)) {
                            _name.text = suggest(now);
                          }
                          widget.onPreview?.call(now, _all);
                        }),
                      ),
                    ),
                  ),
                  if (widget.sharedBy > 1)
                    _row(
                      t,
                      label: '',
                      child: HouseCheckbox(
                        key: const ValueKey('layer-settings-all'),
                        value: _all,
                        label: l10n.layerSettingsAllLayers,
                        onChanged: (on) {
                          setState(() => _all = on);
                          if (_colour case final colour?
                              when colour != widget.definition?.colour) {
                            widget.onPreview?.call(colour, on);
                          }
                        },
                      ),
                    ),
                ],
              ],
            ),
          ),
          dialogFooter(
            t,
            keyPrefix: 'layer-settings',
            actions: [
              HouseButton(
                key: const ValueKey('layer-settings-cancel'),
                onPressed: widget.onCancel,
                child: Text(l10n.cancel),
              ),
              HouseButton(
                key: const ValueKey('layer-settings-confirm'),
                primary: true,
                onPressed: _confirm,
                child: Text(widget.fresh ? l10n.create : l10n.apply),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _row(LumitTheme t, {required String label, required Widget child}) =>
      dialogRow(t, label, child, labelColumn: 90);
}

/// A solid's width and height, each wide enough for 16384.
const double _sizeWell = 84;
