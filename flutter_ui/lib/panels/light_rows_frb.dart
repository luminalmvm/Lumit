
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/scene_layers.dart' show hasNoSurface;
import '../state/ui_state.dart';
import '../state/timeline_columns.dart';
import '../widgets/controls.dart';
import '../widgets/layer_picker.dart';
import 'clip_artwork_binding.dart';
import 'fx_section.dart';
import 'param_row_menu.dart';
import 'transform_rows_frb.dart';

/// What a layer's Orient can be. Towards camera is for a 3D layer, and stays on
/// the list of one that has it, so the row can always say what it holds.
List<BridgeOrient> orientChoices({
  required bool threeD,
  required BridgeLayerKind kind,
  BridgeOrient now = BridgeOrient.off,
}) =>
    [
      BridgeOrient.off,
      BridgeOrient.alongPath,
      if ((threeD && kind != BridgeLayerKind.camera) ||
          now == BridgeOrient.towardsCamera)
        BridgeOrient.towardsCamera,
    ];

String orientLabel(BridgeOrient orient) => switch (orient) {
      BridgeOrient.off => l10n.off,
      BridgeOrient.alongPath => l10n.orientAlongPath,
      BridgeOrient.towardsCamera => l10n.orientTowardsCamera,
    };

enum LayerSetting {
  orient,
  lightType,
  lightSource,
  lightBackground,
  lightBackgroundSource,
  lightFalloff,
  lightCastsShadows,
  castsShadows,
  acceptsShadows,
  holdout,
  acceptsLights;

  TransformSection get section => switch (this) {
        orient => TransformSection.transform,
        lightType ||
        lightSource ||
        lightBackground ||
        lightBackgroundSource ||
        lightFalloff ||
        lightCastsShadows =>
          TransformSection.light,
        castsShadows || acceptsShadows || holdout || acceptsLights =>
          TransformSection.material,
      };

  String get label => switch (this) {
        orient => l10n.transformOrient,
        lightType => l10n.lightType,
        lightSource => l10n.lightSource,
        lightBackground => l10n.lightShowInBackground,
        lightBackgroundSource => l10n.lightBackgroundSource,
        lightFalloff => l10n.lightFalloff,
        lightCastsShadows || castsShadows => l10n.castsShadows,
        acceptsShadows => l10n.acceptsShadows,
        holdout => l10n.holdout,
        acceptsLights => l10n.switchAcceptsLights,
      };
}

/// What a light reads when the read model has none to give, which is never
/// for a light: the shape of a fresh one.
const BridgeLightSettings plainLight = BridgeLightSettings(
  kind: BridgeLightKind.point,
  falloff: BridgeLightFalloff.none,
  twoNode: false,
  castsShadows: false,
  inAir: false,
  noisy: false,
  source: null,
  background: false,
  backgroundSource: null,
);

/// The same for a material, on After Effects' defaults.
const BridgeMaterialSettings plainMaterial = BridgeMaterialSettings(
  castsShadows: BridgeShadowMode.off,
  acceptsShadows: BridgeShadowMode.on_,
  holdout: false,
);

/// The choice rows a layer shows, in order.
///
/// Falloff is only for the kinds that are somewhere: a parallel light is too
/// far away to fall off, and an ambient one is not anywhere at all.
List<LayerSetting> layerSettings({
  required BridgeLayerKind kind,
  BridgeLightSettings? light,
  bool threeD = false,
  bool twoNode = false,
}) {
  if (kind == BridgeLayerKind.audio || kind == BridgeLayerKind.bus) return [];
  if (kind != BridgeLayerKind.light) {
    return [
      // A two-node camera is aimed already.
      if (!twoNode) LayerSetting.orient,
      if (threeD &&
          kind != BridgeLayerKind.camera &&
          (!hasNoSurface(kind) || kind == BridgeLayerKind.cloud)) ...[
        LayerSetting.castsShadows,
        LayerSetting.acceptsShadows,
        if (kind == BridgeLayerKind.model || kind == BridgeLayerKind.mesh)
          LayerSetting.holdout,
        if (kind != BridgeLayerKind.cloud) LayerSetting.acceptsLights,
      ],
    ];
  }
  final s = light ?? plainLight;
  final surround = s.kind == BridgeLightKind.environment;
  return [
    LayerSetting.lightType,
    if (surround) ...[
      LayerSetting.lightSource,
      LayerSetting.lightBackground,
      if (s.background) LayerSetting.lightBackgroundSource,
    ],
    if (lightFallsOff(s.kind)) LayerSetting.lightFalloff,
    // Ambient and environment light come from no one place, so they have
    // nowhere to cast from.
    if (lightCasts(s.kind)) LayerSetting.lightCastsShadows,
  ];
}

/// Whether layer [l] has a picture an Environment light can read. A model, a
/// light or an adjustment doesn't, whatever else it draws.
bool canSurround(LumitUiState ui, BridgeLayerEntry l) => switch (l.info.kind) {
      BridgeLayerKind.footage ||
      BridgeLayerKind.sequence ||
      BridgeLayerKind.solid ||
      BridgeLayerKind.precomp ||
      BridgeLayerKind.text ||
      BridgeLayerKind.shape =>
        ui.model.media.hasPicture(l),
      _ => false,
    };

bool feedsEnvironment(List<BridgeLayerEntry> stack, UuidValue id) =>
    stack.any((e) =>
        e.info.light?.kind == BridgeLightKind.environment &&
        (e.info.light?.source == id || e.info.light?.backgroundSource == id));

bool lightFallsOff(BridgeLightKind kind) =>
    kind == BridgeLightKind.point ||
    kind == BridgeLightKind.spot ||
    kind == BridgeLightKind.area;

bool lightCasts(BridgeLightKind kind) =>
    kind != BridgeLightKind.ambient && kind != BridgeLightKind.environment;

bool lightAims(BridgeLightKind kind) =>
    kind == BridgeLightKind.spot ||
    kind == BridgeLightKind.parallel ||
    kind == BridgeLightKind.area;

String lightKindLabel(BridgeLightKind kind) => switch (kind) {
      BridgeLightKind.point => l10n.lightPoint,
      BridgeLightKind.spot => l10n.lightSpot,
      BridgeLightKind.area => l10n.lightArea,
      BridgeLightKind.parallel => l10n.lightParallel,
      BridgeLightKind.ambient => l10n.lightAmbient,
      BridgeLightKind.environment => l10n.lightEnvironment,
    };

String shadowModeLabel(BridgeShadowMode mode) => switch (mode) {
      BridgeShadowMode.off => l10n.off,
      BridgeShadowMode.on_ => l10n.shadowsOn,
      BridgeShadowMode.only => l10n.shadowsOnly,
    };

String lightFalloffLabel(BridgeLightFalloff falloff) => switch (falloff) {
      BridgeLightFalloff.none => l10n.none,
      BridgeLightFalloff.smooth => l10n.lightFalloffSmooth,
      BridgeLightFalloff.inverseSquareClamped =>
        l10n.lightFalloffInverseSquare,
    };

BridgeLightSettings lightSettingsWith(
  BridgeLightSettings s, {
  BridgeLightKind? kind,
  BridgeLightFalloff? falloff,
  bool? twoNode,
  bool? castsShadows,
  (UuidValue?,)? source,
  bool? background,
  (UuidValue?,)? backgroundSource,
}) =>
    BridgeLightSettings(
      kind: kind ?? s.kind,
      falloff: falloff ?? s.falloff,
      twoNode: twoNode ?? s.twoNode,
      castsShadows: castsShadows ?? s.castsShadows,
      inAir: s.inAir,
      noisy: s.noisy,
      source: source == null ? s.source : source.$1,
      background: background ?? s.background,
      backgroundSource:
          backgroundSource == null ? s.backgroundSource : backgroundSource.$1,
    );

/// One choice row. Each pick is one op, so one undo step.
class LayerSettingRowFrb extends StatelessWidget {
  final LayerReference layer;
  final ClipArtworkBinding? artwork;
  final LayerSetting setting;
  final BridgeLightSettings? light;
  final BridgeMaterialSettings? material;
  final bool acceptsLights;
  final VoidCallback onChanged;

  final BridgeOrient orient;
  final bool threeD;
  final BridgeLayerKind kind;

  /// The Timeline's value column, or null in the Effect controls panel, which
  /// lays the row out as its two columns.
  final ValueColumn? valueColumn;
  final String keyPrefix;

  const LayerSettingRowFrb({
    super.key,
    required this.layer,
    this.artwork,
    required this.setting,
    required this.light,
    this.material,
    this.acceptsLights = true,
    required this.onChanged,
    this.orient = BridgeOrient.off,
    this.threeD = false,
    this.kind = BridgeLayerKind.footage,
    this.valueColumn,
    this.keyPrefix = 'tf',
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final s = light ?? plainLight;
    final m = material ?? plainMaterial;
    void edit(void Function(LayerReference) write) {
      final binding = artwork;
      if (binding == null) {
        write(layer);
      } else {
        binding.edit(write);
      }
      onChanged();
    }
    void shadows(
        {BridgeShadowMode? casts, BridgeShadowMode? accepts, bool? holdout}) {
      edit((target) => target.setMaterialSettings(
        settings: BridgeMaterialSettings(
          castsShadows: casts ?? m.castsShadows,
          acceptsShadows: accepts ?? m.acceptsShadows,
          holdout: holdout ?? m.holdout,
        ),
      ));
    }

    void write(BridgeLightSettings next) {
      edit((target) => target.setLightSettings(settings: next));
    }

    void lights(bool on) {
      edit((target) => target.setSwitch(switch_: BridgeLayerSwitch.acceptsLights, on_: on));
    }

    final key = ValueKey<String>('$keyPrefix-${setting.name}');
    ParamMenu menuOf<T>(List<T> options, T now, String Function(T) label,
            ValueChanged<T> pick, T fallback) =>
        ParamMenu(
          own: (close) => [
            for (final (i, o) in options.indexed)
              MenuRow(
                key: ValueKey<String>('$keyPrefix-${setting.name}-menu-$i'),
                onPressed: () {
                  close();
                  if (o != now || o is bool) pick(o);
                },
                child: MenuLabel(label(o), ticked: o == now),
              ),
          ],
          reset: () => pick(fallback),
          canReset: now != fallback,
        );
    final menu = switch (setting) {
      LayerSetting.orient => menuOf(
          orientChoices(threeD: threeD, kind: kind, now: orient),
          orient,
          orientLabel,
          (o) => edit((target) => target.setOrient(orient: o)),
          BridgeOrient.off),
      LayerSetting.lightType => menuOf(BridgeLightKind.values, s.kind,
          lightKindLabel, (k) => write(lightSettingsWith(s, kind: k)),
          plainLight.kind),
      LayerSetting.lightSource => ParamMenu(
          reset: () => write(lightSettingsWith(s, source: (null,))),
          canReset: s.source != null),
      LayerSetting.lightBackground => menuOf(
          const [true], s.background, (_) => setting.label,
          (_) => write(lightSettingsWith(s, background: !s.background)),
          plainLight.background),
      LayerSetting.lightBackgroundSource => ParamMenu(
          reset: () =>
              write(lightSettingsWith(s, backgroundSource: (null,))),
          canReset: s.backgroundSource != null),
      LayerSetting.lightFalloff => menuOf(
          BridgeLightFalloff.values,
          s.falloff,
          lightFalloffLabel,
          (f) => write(lightSettingsWith(s, falloff: f)),
          plainLight.falloff),
      LayerSetting.lightCastsShadows => menuOf(
          const [true], s.castsShadows, (_) => setting.label,
          (_) => write(lightSettingsWith(s, castsShadows: !s.castsShadows)),
          plainLight.castsShadows),
      LayerSetting.castsShadows => menuOf(BridgeShadowMode.values,
          m.castsShadows, shadowModeLabel, (v) => shadows(casts: v),
          plainMaterial.castsShadows),
      LayerSetting.acceptsShadows => menuOf(BridgeShadowMode.values,
          m.acceptsShadows, shadowModeLabel, (v) => shadows(accepts: v),
          plainMaterial.acceptsShadows),
      LayerSetting.holdout => menuOf(const [true], m.holdout,
          (_) => setting.label, (_) => shadows(holdout: !m.holdout), false),
      LayerSetting.acceptsLights => menuOf(const [true], acceptsLights,
          (_) => setting.label, (_) => lights(!acceptsLights), true),
    };
    final control = switch (setting) {
      LayerSetting.orient => BareDropdown<BridgeOrient>(
          key: key,
          dense: valueColumn != null,
          value: orient,
          options: orientChoices(threeD: threeD, kind: kind, now: orient),
          label: orientLabel,
          onChanged: (o) => edit((target) => target.setOrient(orient: o)),
        ),
      LayerSetting.lightType => BareDropdown<BridgeLightKind>(
          key: key,
          dense: valueColumn != null,
          value: s.kind,
          options: BridgeLightKind.values,
          label: lightKindLabel,
          onChanged: (k) => write(lightSettingsWith(s, kind: k)),
        ),
      LayerSetting.lightSource => LayerPicker(
          key: key,
          dense: valueColumn != null,
          layers: Provider.of<LumitUiState>(context, listen: false)
              .model
              .layers,
          value: s.source,
          empty: l10n.none,
          missing: l10n.missingLayer,
          offered: (l) => canSurround(context.read<LumitUiState>(), l),
          onChanged: (id) => write(lightSettingsWith(s, source: (id,))),
        ),
      LayerSetting.lightBackground => Align(
          alignment: Alignment.centerLeft,
          child: HouseCheckbox(
            key: key,
            value: s.background,
            onChanged: (on) => write(lightSettingsWith(s, background: on)),
          ),
        ),
      LayerSetting.lightBackgroundSource => LayerPicker(
          key: key,
          dense: valueColumn != null,
          layers: Provider.of<LumitUiState>(context, listen: false)
              .model
              .layers,
          value: s.backgroundSource,
          empty: l10n.none,
          missing: l10n.missingLayer,
          offered: (l) => canSurround(context.read<LumitUiState>(), l),
          onChanged: (id) =>
              write(lightSettingsWith(s, backgroundSource: (id,))),
        ),
      LayerSetting.lightFalloff => BareDropdown<BridgeLightFalloff>(
          key: key,
          dense: valueColumn != null,
          value: s.falloff,
          options: BridgeLightFalloff.values,
          label: lightFalloffLabel,
          onChanged: (f) => write(lightSettingsWith(s, falloff: f)),
        ),
      LayerSetting.lightCastsShadows => Align(
          alignment: AlignmentDirectional.centerStart,
          child: HouseCheckbox(
            key: key,
            value: s.castsShadows,
            onChanged: (on) => write(lightSettingsWith(s, castsShadows: on)),
          ),
        ),
      LayerSetting.castsShadows => BareDropdown<BridgeShadowMode>(
          key: key,
          dense: valueColumn != null,
          value: m.castsShadows,
          options: BridgeShadowMode.values,
          label: shadowModeLabel,
          onChanged: (v) => shadows(casts: v),
        ),
      LayerSetting.acceptsShadows => BareDropdown<BridgeShadowMode>(
          key: key,
          dense: valueColumn != null,
          value: m.acceptsShadows,
          options: BridgeShadowMode.values,
          label: shadowModeLabel,
          onChanged: (v) => shadows(accepts: v),
        ),
      LayerSetting.holdout => Align(
          alignment: AlignmentDirectional.centerStart,
          child: HouseCheckbox(
            key: key,
            value: m.holdout,
            onChanged: (on) => shadows(holdout: on),
          ),
        ),
      LayerSetting.acceptsLights => Align(
          alignment: AlignmentDirectional.centerStart,
          child: HouseCheckbox(
            key: key,
            value: acceptsLights,
            onChanged: lights,
          ),
        ),
    };
    final col = valueColumn;
    final name = Text(t.propertyCase(setting.label),
        style: col == null ? t.body : t.body.copyWith(color: t.textMuted),
        overflow: TextOverflow.ellipsis);
    if (col == null) {
      return ParamRowMenu(
        menu: menu,
        child: fxTwoColumnRow(context: context, name: name, control: control),
      );
    }
    return ParamRowMenu(
      menu: menu,
      child: Row(
        children: [
          // Where a stopwatch's button and the gap after it would be, so the
          // name lines up with the keyframed rows'.
          const SizedBox(width: fxKeyframeGutter + 10),
          Expanded(child: name),
          SizedBox(
            width: col.width,
            child: Align(
                alignment: AlignmentDirectional.centerStart, child: control),
          ),
          SizedBox(width: col.rightInset),
        ],
      ),
    );
  }
}
