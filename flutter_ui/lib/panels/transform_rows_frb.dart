import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'animation_lane_controls.dart';
import 'animation_lanes.dart';
// A layer's Transform properties as editable rows — the one implementation of
// them, used by both panels that show them.
//
// The Effect controls panel wraps these in its Transform card; the Timeline
// twirls them open under a layer. They were the Effect controls card's private
// business first, and the Timeline's fold-out would have been a second copy of
// the same eleven properties, the same staging, and the same preview throttle —
// which is exactly the kind of copy that drifts. So they moved here whole.
//
// **What a row is.** Keyframe controls (the stopwatch and the ◄ ◆ ► navigator),
// a label, and one draggable value per axis. A property group that has more than
// one axis — Position is x and y — is *one* row with one stopwatch, because a
// control that says "Position" has to act on Position; the axes are separate
// properties underneath (which is what makes a per-axis curve possible) and are
// committed together as one op.
//
// **What a drag costs.** One undo step, not one per tick. A tick stages the new
// value locally and stages the release's own write, which the picture and the
// sound follow while the document is never touched; only the release commits.
// An animated property is not draggable at all —
// writing a static value over a curve would delete it — and says so instead.

import '../state/effect_target.dart' show StackGraphReference;
import '../state/preview_throttle.dart';
import '../state/staged_edit.dart';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'picture_crop.dart';
import 'preset_save.dart' show saveBuiltInTransform;
import '../state/file_dialogs.dart' show pickPresetToOpen;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/template.dart' show BridgeRowKind;
import 'package:provider/provider.dart';

import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/menu_animation_frb.dart' show toggleKeysAtPlayhead;
import '../shell/menu_bar_frb.dart' show MenuEntry;
import '../shell/menu_layer_frb.dart'
    show freshTransform, onSelection, transformRows;
import '../state/comp_time.dart';
import '../state/scene_layers.dart' show hasNoSurface;
import '../state/template_controls.dart' show ControlRow;
import '../state/timeline_columns.dart';
import '../theme/theme.dart' show ShapeTokens;
import '../widgets/angle_dial.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'control_rows.dart' show ControlMark, transformControlRow;
import 'drive_chain.dart' show wiggleExpression;
import 'graph_editor_frb.dart';
import 'graph_maths.dart' show keysWithKeyOnCurve;
import 'fx_key_strip.dart';
import 'fx_section.dart';
import 'keyframe_controls_frb.dart';
import '../state/property_changes.dart';
import 'clip_artwork_binding.dart';
import 'clip_property_edit.dart';
import 'layer_fold_frb.dart' show PlacementTransform, transformGroupPath, FoldTransformRow, asOneUndoStep;
import 'light_rows_frb.dart';
import 'param_row_menu.dart';
import 'timeline_extras_frb.dart' show showMenuAt;
import 'timeline_layer_menu_frb.dart' show showMenuEntriesAt;
import '../state/expression_language.dart' show PropertyRef;
import 'expression_editor.dart'
    show axisAsKeys, expressionAsKeys, expressionTakenOff, showExpressionEditor;
import 'property_link.dart';
import '../state/colour_links.dart';
import 'reaction_marks.dart';

class TransformAxis {
  final BridgeTransformProp prop;
  final String? suffix;
  final double min;
  final double max;
  final int decimals;
  final double speed;

  /// A rotation counts whole turns beside its degrees; an angle that is not
  /// a turn, a cone's, does not.
  final bool turns;
  const TransformAxis(
    this.prop, {
    this.suffix,
    this.min = -100000,
    this.max = 100000,
    this.decimals = 1,
    this.speed = 1,
    this.turns = true,
  });
}

enum TransformSection { transform, camera, light, material }

class TransformGroup {
  final String label;
  final List<TransformAxis> axes;

  /// The pair this row came out of, or null on Rotation and Opacity, which have
  /// nothing to separate. It is what the row's menu acts on.
  final BridgeTransformPair? pair;

  final BridgeAxisMode mode;

  /// The heading the row sits under: a camera's lens numbers and a light's
  /// own are options rather than placement (docs/impl/camera.md §1), so the
  /// fold-out puts their own heading in front of them.
  final TransformSection section;

  final bool colour;

  final BridgeRowKind? control;

  const TransformGroup(
    this.label,
    this.axes, {
    this.pair,
    this.mode = BridgeAxisMode.combined,
    this.section = TransformSection.transform,
    this.colour = false,
    this.control = BridgeRowKind.transform,
  });

  bool get isLinked => mode == BridgeAxisMode.linked && axes.length > 1;
}

/// Whether a layer of this kind has a 3D switch to flip.
///
/// A Camera, a Light, a Model layer and a 3D shape are three-dimensional by
/// being what they are (docs/impl/camera.md §1), so the switch would be one you
/// cannot turn off: the Timeline leaves their cell blank and the Layer menu
/// skips them.
bool hasThreeDSwitch(BridgeLayerKind kind) =>
    kind != BridgeLayerKind.camera &&
    kind != BridgeLayerKind.light &&
    kind != BridgeLayerKind.model &&
    kind != BridgeLayerKind.mesh;

/// Whether a layer of this kind carries the visibility eye.
///
/// A camera puts no pixels on the screen and keeps the eye all the same: on a
/// camera the switch is what makes it the composition's active one
/// (docs/impl/camera.md §6), which is the most useful thing on the row.
bool hasVisibilitySwitch(BridgeLayerKind kind, {required bool hasPicture}) =>
    hasPicture || kind == BridgeLayerKind.camera;

/// The rows a layer shows, in order.
///
/// The 3D rows (Position z, Rotation x, Rotation y) appear only on a 3D layer: a
/// 2D layer showing controls that cannot do anything is worse than not showing
/// them. Exposed as a list rather than built inline because the Timeline has to
/// know *how many* rows a layer will take before it draws them — its lanes have
/// to leave exactly that much room or the bars stop lining up with the names.
///
/// **Separated axes are more rows, not different data**. The axes are
/// separate scalar properties in the document whatever the mode says; a
/// separated pair simply hands each of them a row of its own, with its own
/// stopwatch, its own lane and its own curve. Which is why every surface that
/// walks this list — the fold-out, the lanes, the graph editor, the Effect
/// controls card — follows without knowing the feature exists.
///
/// **A camera and a light show a different list.** Neither has an anchor, a
/// scale or an opacity - they are viewpoints, not pictures - and both carry z
/// whatever the 3D switch says, because being three-dimensional is what they
/// are (docs/impl/camera.md §1). A camera adds its point of interest when it
/// is two-node, and the four lens numbers the fold-out heads with Camera
/// options. A light adds its point of interest when it is aimed, and the
/// numbers its kind has under Light options.
List<TransformGroup> transformGroups({
  required bool threeD,
  required BridgeAxisModes modes,
  BridgeLayerKind kind = BridgeLayerKind.footage,
  bool twoNode = false,
  BridgeLightSettings? light,
  BridgeMaterialSettings? material,
  bool ownColour = false,
}) {
  List<TransformGroup> pairRows(
    BridgeTransformPair pair,
    String label,
    List<String> axisLabels,
    List<TransformAxis> axes,
  ) {
    final mode = switch (pair) {
      BridgeTransformPair.anchor => modes.anchor,
      BridgeTransformPair.position => modes.position,
      BridgeTransformPair.scale => modes.scale,
    };
    if (mode != BridgeAxisMode.separated) {
      return [TransformGroup(label, axes, pair: pair, mode: mode)];
    }
    return [
      for (var i = 0; i < axes.length; i++)
        TransformGroup(axisLabels[i], [axes[i]], pair: pair, mode: mode),
    ];
  }

  final orientation = TransformGroup(l10n.transformOrientation, const [
    TransformAxis(BridgeTransformProp.orientationX,
        suffix: '°', speed: 0.5, turns: false),
    TransformAxis(BridgeTransformProp.orientationY,
        suffix: '°', speed: 0.5, turns: false),
    TransformAxis(BridgeTransformProp.orientationZ,
        suffix: '°', speed: 0.5, turns: false),
  ]);

  List<TransformGroup> placement({bool placed = true}) => [
        if (placed)
          ...pairRows(
          BridgeTransformPair.position,
          l10n.transformPosition,
          [
            l10n.transformPositionX,
            l10n.transformPositionY,
            l10n.transformPositionZ,
          ],
          const [
            TransformAxis(BridgeTransformProp.positionX),
            TransformAxis(BridgeTransformProp.positionY),
            TransformAxis(BridgeTransformProp.positionZ),
          ],
        ),
        orientation,
        TransformGroup(l10n.transformRotationX, const [
          TransformAxis(BridgeTransformProp.rotationX, suffix: '°', speed: 0.5),
        ]),
        TransformGroup(l10n.transformRotationY, const [
          TransformAxis(BridgeTransformProp.rotationY, suffix: '°', speed: 0.5),
        ]),
        TransformGroup(l10n.transformRotation, const [
          TransformAxis(BridgeTransformProp.rotation, suffix: '°', speed: 0.5),
        ]),
      ];

  if (kind == BridgeLayerKind.audio || kind == BridgeLayerKind.bus) return [];
  if (kind == BridgeLayerKind.camera) {
    return [
      // Inert on a one-node camera, so it is not shown there: the rows a
      // camera has follow how it aims.
      if (twoNode)
        TransformGroup(l10n.transformPointOfInterest, const [
          TransformAxis(BridgeTransformProp.poiX),
          TransformAxis(BridgeTransformProp.poiY),
          TransformAxis(BridgeTransformProp.poiZ),
        ]),
      ...placement(),
      TransformGroup(l10n.sourceZoom, const [
        TransformAxis(BridgeTransformProp.zoom,
            min: 1, decimals: 0, speed: 4),
      ], section: TransformSection.camera),
      TransformGroup(l10n.cameraFocusDistance, const [
        TransformAxis(BridgeTransformProp.focusDistance,
            min: 1, decimals: 0, speed: 4),
      ], section: TransformSection.camera),
      TransformGroup(l10n.cameraAperture, const [
        TransformAxis(BridgeTransformProp.aperture, min: 0),
      ], section: TransformSection.camera),
      TransformGroup(l10n.cameraBlurLevel, const [
        TransformAxis(BridgeTransformProp.blurLevel,
            suffix: '%', min: 0, max: 100, decimals: 0, speed: 0.5),
      ], section: TransformSection.camera),
    ];
  }
  if (kind == BridgeLayerKind.light) {
    final s = light ?? plainLight;
    const option = TransformSection.light;
    return [
      if (s.twoNode && lightAims(s.kind))
        TransformGroup(l10n.transformPointOfInterest, const [
          TransformAxis(BridgeTransformProp.poiX),
          TransformAxis(BridgeTransformProp.poiY),
          TransformAxis(BridgeTransformProp.poiZ),
        ]),
      ...placement(placed: s.kind != BridgeLightKind.environment),
      TransformGroup(l10n.lightIntensity, const [
        TransformAxis(BridgeTransformProp.lightIntensity,
            suffix: '%', decimals: 0, speed: 0.5),
      ], section: option),
      TransformGroup(
          l10n.lightColour,
          const [
            TransformAxis(BridgeTransformProp.lightColourR, min: 0),
            TransformAxis(BridgeTransformProp.lightColourG, min: 0),
            TransformAxis(BridgeTransformProp.lightColourB, min: 0),
          ],
          section: option,
          colour: true),
      if (s.kind == BridgeLightKind.spot) ...[
        TransformGroup(l10n.lightConeAngle, const [
          TransformAxis(BridgeTransformProp.coneAngle,
              suffix: '°', min: 0, max: 180, speed: 0.5, turns: false),
        ], section: option),
        TransformGroup(l10n.lightConeFeather, const [
          TransformAxis(BridgeTransformProp.coneFeather,
              suffix: '%', min: 0, max: 100, decimals: 0, speed: 0.5),
        ], section: option),
      ],
      if (s.kind == BridgeLightKind.area)
        TransformGroup(l10n.size, [
          TransformAxis(BridgeTransformProp.lightWidth,
              suffix: l10n.unitSymbolPx, min: 0, decimals: 0),
          TransformAxis(BridgeTransformProp.lightHeight,
              suffix: l10n.unitSymbolPx, min: 0, decimals: 0),
        ], section: option),
      if (lightFallsOff(s.kind) && s.falloff != BridgeLightFalloff.none)
        TransformGroup(l10n.lightRadius, [
          TransformAxis(BridgeTransformProp.lightRadius,
              suffix: l10n.unitSymbolPx, min: 0, decimals: 0, speed: 2),
        ], section: option),
      if (lightFallsOff(s.kind) && s.falloff == BridgeLightFalloff.smooth)
        TransformGroup(l10n.lightFalloffDistance, [
          TransformAxis(BridgeTransformProp.falloffDistance,
              suffix: l10n.unitSymbolPx, min: 0, decimals: 0, speed: 2),
        ], section: option),
      if (s.kind == BridgeLightKind.environment && s.background)
        TransformGroup(l10n.lightBackgroundBlur, const [
          TransformAxis(BridgeTransformProp.backgroundBlur,
              suffix: '%', min: 0, max: 100, decimals: 0, speed: 0.5),
        ], section: option),
      if (s.castsShadows && lightCasts(s.kind)) ...[
        TransformGroup(l10n.lightShadowDarkness, const [
          TransformAxis(BridgeTransformProp.shadowDarkness,
              suffix: '%', min: 0, max: 100, decimals: 0, speed: 0.5),
        ], section: option),
        TransformGroup(l10n.lightShadowDiffusion, [
          TransformAxis(BridgeTransformProp.shadowDiffusion,
              suffix: l10n.unitSymbolPx, min: 0, decimals: 0, speed: 0.5),
        ], section: option),
      ],
      // How it shows in the air, and once it does, what the air is like. An
      // ambient or environment light comes from nowhere, so it has no beam
      // to show.
      if (lightCasts(s.kind))
        TransformGroup(l10n.lightVolumetric, const [
          TransformAxis(BridgeTransformProp.hazeAmount,
              suffix: '%', min: 0, decimals: 0, speed: 0.5),
        ], section: option),
      if (lightCasts(s.kind) && s.inAir) ...[
        TransformGroup(l10n.lightHazeDensity, const [
          TransformAxis(BridgeTransformProp.hazeDensity,
              suffix: '%', min: 0, decimals: 0, speed: 0.5),
        ], section: option),
        TransformGroup(
            l10n.lightHazeColour,
            const [
              TransformAxis(BridgeTransformProp.hazeColourR, min: 0),
              TransformAxis(BridgeTransformProp.hazeColourG, min: 0),
              TransformAxis(BridgeTransformProp.hazeColourB, min: 0),
            ],
            section: option,
            colour: true),
        TransformGroup(l10n.lightHeightFalloff, const [
          TransformAxis(BridgeTransformProp.hazeFalloff,
              suffix: '%', min: 0, decimals: 0, speed: 0.5),
        ], section: option),
        TransformGroup(l10n.lightForwardScatter, const [
          TransformAxis(BridgeTransformProp.hazeScatter,
              suffix: '%', min: -100, max: 100, decimals: 0, speed: 0.5),
        ], section: option),
        TransformGroup(l10n.lightNoise, const [
          TransformAxis(BridgeTransformProp.hazeNoise,
              suffix: '%', min: 0, max: 100, decimals: 0, speed: 0.5),
        ], section: option),
      ],
      if (lightCasts(s.kind) && s.inAir && s.noisy) ...[
        TransformGroup(l10n.lightNoiseSize, [
          TransformAxis(BridgeTransformProp.hazeNoiseSize,
              suffix: l10n.unitSymbolPx, min: 0, decimals: 0, speed: 2),
        ], section: option),
        TransformGroup(l10n.lightNoiseSpeed, [
          TransformAxis(BridgeTransformProp.hazeNoiseSpeed,
              suffix: l10n.unitPerSecond(l10n.unitSymbolPx),
              decimals: 0,
              speed: 0.5),
        ], section: option),
      ],
    ];
  }

  return [
    ...pairRows(
      BridgeTransformPair.anchor,
      l10n.transformAnchorPoint,
      [
        l10n.transformAnchorPointX,
        l10n.transformAnchorPointY,
        if (threeD) l10n.transformAnchorPointZ,
      ],
      [
        const TransformAxis(BridgeTransformProp.anchorX),
        const TransformAxis(BridgeTransformProp.anchorY),
        if (threeD) const TransformAxis(BridgeTransformProp.anchorZ),
      ],
    ),
    ...pairRows(
      BridgeTransformPair.position,
      l10n.transformPosition,
      [
        l10n.transformPositionX,
        l10n.transformPositionY,
        if (threeD) l10n.transformPositionZ,
      ],
      [
        const TransformAxis(BridgeTransformProp.positionX),
        const TransformAxis(BridgeTransformProp.positionY),
        if (threeD) const TransformAxis(BridgeTransformProp.positionZ),
      ],
    ),
    ...pairRows(
      BridgeTransformPair.scale,
      l10n.transformScale,
      [
        l10n.transformScaleX,
        l10n.transformScaleY,
        if (threeD) l10n.transformScaleZ,
      ],
      [
        const TransformAxis(BridgeTransformProp.scaleX, suffix: '%'),
        const TransformAxis(BridgeTransformProp.scaleY, suffix: '%'),
        if (threeD)
          const TransformAxis(BridgeTransformProp.scaleZ, suffix: '%'),
      ],
    ),
    if (threeD) orientation,
    TransformGroup(l10n.transformRotation, const [
      TransformAxis(BridgeTransformProp.rotation, suffix: '°', speed: 0.5),
    ]),
    if (threeD) ...[
      TransformGroup(l10n.transformRotationX, const [
        TransformAxis(BridgeTransformProp.rotationX, suffix: '°', speed: 0.5),
      ]),
      TransformGroup(l10n.transformRotationY, const [
        TransformAxis(BridgeTransformProp.rotationY, suffix: '°', speed: 0.5),
      ]),
    ],
    TransformGroup(l10n.transformOpacity, [
      TransformAxis(BridgeTransformProp.opacity,
          suffix: '%', min: 0, max: 100, decimals: 0, speed: 0.5),
    ]),
    if (ownColour) ownColourGroup(kind),
    // How a 3D layer takes the comp's lights, as After Effects has it. A null
    // has no picture to light, and a model's or a 3D shape's materials have
    // their own rows.
    if (threeD &&
        !hasNoSurface(kind) &&
        kind != BridgeLayerKind.model &&
        kind != BridgeLayerKind.mesh) ...[
      for (final (label, prop) in [
        if (material?.castsShadows != BridgeShadowMode.off)
          (l10n.materialLightTransmission, BridgeTransformProp.lightTransmission),
        (l10n.materialAmbient, BridgeTransformProp.ambient),
        (l10n.materialDiffuse, BridgeTransformProp.diffuse),
        (l10n.materialSpecular, BridgeTransformProp.specular),
        (l10n.materialShininess, BridgeTransformProp.shininess),
        (l10n.materialMetal, BridgeTransformProp.metal),
        (l10n.materialReflection, BridgeTransformProp.reflection),
        (l10n.materialGrazing, BridgeTransformProp.grazing),
      ])
        TransformGroup(label, [
          TransformAxis(prop,
              suffix: '%', min: 0, max: 100, decimals: 0, speed: 0.5),
        ], section: TransformSection.material),
      TransformGroup(
          l10n.materialGrazingColour,
          const [
            TransformAxis(BridgeTransformProp.grazingColourR, min: 0),
            TransformAxis(BridgeTransformProp.grazingColourG, min: 0),
            TransformAxis(BridgeTransformProp.grazingColourB, min: 0),
          ],
          section: TransformSection.material,
          colour: true),
    ],
  ];
}

TransformGroup ownColourGroup(BridgeLayerKind kind) {
  final text = kind == BridgeLayerKind.text || kind == BridgeLayerKind.model;
  return TransformGroup(
      text ? l10n.toolFill : l10n.transformColour,
      const [
        TransformAxis(BridgeTransformProp.ownColourR, min: 0),
        TransformAxis(BridgeTransformProp.ownColourG, min: 0),
        TransformAxis(BridgeTransformProp.ownColourB, min: 0),
      ],
      colour: true,
      control: text ? BridgeRowKind.textFill : null);
}

/// A layer's transform rows, all of them.
///
/// The Effect controls card shows the whole set; the Timeline's fold-out draws
/// them one at a time (its lanes are per row), so the row itself is the widget
/// that carries the behaviour and this is a Column of them.
class TransformRowsFrb extends StatelessWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final ClipArtworkBinding? artwork;
  final BridgeClip? placement;

  /// The layer's transform and 3D flag, from the read model — so
  /// drawing the rows costs no bridge calls.
  final BridgeTransform transform;
  final bool threeD;

  final BridgeLayerKind kind;
  final bool twoNode;
  final BridgeLightSettings? light;

  final bool acceptsLights;
  final BridgeMaterialSettings? material;

  final BridgeAxisModes axisModes;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  /// Prefixes every row's widget key, so the same rows in two panels do not
  /// collide when both are on screen.
  final String keyPrefix;

  /// A fixed height per row, for a caller that has to line something up beside
  /// them (the Timeline's lanes). Null lets each row take what it needs.
  final double? rowHeight;

  final EdgeInsets rowPadding;

  final bool twoColumn;

  final bool ownColour;

  const TransformRowsFrb({
    super.key,
    required this.comp,
    required this.layer,
    this.artwork,
    this.placement,
    required this.transform,
    required this.threeD,
    this.kind = BridgeLayerKind.footage,
    this.twoNode = false,
    this.light,
    this.acceptsLights = true,
    this.material,
    required this.axisModes,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.keyPrefix = 'tf',
    this.rowHeight,
    this.rowPadding = const EdgeInsets.symmetric(vertical: 2),
    this.twoColumn = false,
    this.ownColour = true,
    this.filter = '',
  });

  /// The panel's row filter, lowercase: only the groups whose name holds it
  /// are drawn. Empty draws them all.
  final String filter;

  /// One widget per transform row — for a caller that has to put each row in its
  /// own chrome (the Effect controls panel's hairline-separated rows). A
  /// section's choice rows come first in it, as they do in the fold-out.
  List<Widget> rows(BuildContext context) {
    final settings = layerSettings(
        kind: kind, light: light, threeD: threeD, twoNode: twoNode);
    final out = <Widget>[];
    TransformSection? last;
    final seen = <TransformSection>{};
    void options(TransformSection section) {
      seen.add(section);
      bool kept(LayerSetting s) =>
          filter.isEmpty || s.label.toLowerCase().contains(filter);
      if (filter.isNotEmpty &&
          !settings.any((s) => s.section == section && kept(s))) {
        return;
      }
      final heading = switch (section) {
        TransformSection.transform => null,
        TransformSection.camera => l10n.cameraOptions,
        TransformSection.light => l10n.lightOptions,
        TransformSection.material => l10n.materialOptions,
      };
      if (twoColumn && heading != null) out.add(_OptionsHeading(heading));
      if (placement != null) return;
      for (final setting in settings) {
        if (setting.section != section || !kept(setting)) continue;
        out.add(LayerSettingRowFrb(
          layer: layer,
          artwork: artwork,
          setting: setting,
          light: light,
          material: material,
          acceptsLights: acceptsLights,
          onChanged: onChanged,
          orient: transform.orient,
          threeD: threeD,
          kind: kind,
          keyPrefix: keyPrefix,
        ));
      }
    }

    for (final group in transformGroups(
        threeD: threeD,
        modes: axisModes,
        kind: kind,
        twoNode: twoNode,
        light: light,
        material: material,
        ownColour: ownColour && transform.ownColour != null)) {
      if (filter.isNotEmpty &&
          !engineLabel(group.label).toLowerCase().contains(filter)) {
        continue;
      }
      if (group.section != last) {
        last = group.section;
        options(group.section);
      }
      out.add(TransformRowFrb(
        comp: comp,
        layer: layer,
        artwork: artwork,
        placement: placement,
        transform: transform,
        group: group,
        playheadFrame: playheadFrame,
        onSeek: onSeek,
        onChanged: onChanged,
        keyPrefix: keyPrefix,
        rowHeight: rowHeight,
        rowPadding: rowPadding,
        twoColumn: twoColumn,
      ));
    }
    for (final section in {for (final s in settings) s.section}) {
      if (!seen.contains(section)) options(section);
    }
    return out;
  }

  @override
  Widget build(BuildContext context) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: rows(context),
      );
}

class _OptionsHeading extends StatelessWidget {
  final String label;
  const _OptionsHeading(this.label);

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return SizedBox(
      height: fxRowHeight(t),
      child: Padding(
        padding: const EdgeInsetsDirectional.only(start: fxKeyColumnWidth + 4),
        child: Align(
          alignment: AlignmentDirectional.centerStart,
          child: Text(t.kickerCase(label), style: t.kicker),
        ),
      ),
    );
  }
}

class TransformRowFrb extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final ClipArtworkBinding? artwork;
  final BridgeClip? placement;

  /// The layer's transform as the owner last read it — one read shared by all
  /// the rows, rather than one crossing per row.
  final BridgeTransform transform;
  final TransformGroup group;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;
  final String keyPrefix;
  final double? rowHeight;
  final EdgeInsets rowPadding;

  /// When set (the Timeline's fold-out), the value cells share this fixed
  /// span, starting at its left edge, so the values sit exactly under the
  /// render-switch column group whatever order the groups are dragged into (docs/07 §4.3).
  final ValueColumn? valueColumn;

  /// Clicking the property's *name* selects it for the graph editor
  /// (docs/07 §4.3) — the name, not the whole row, so grabbing a value field
  /// or a stopwatch never re-aims the graph.
  final VoidCallback? onLabelTap;

  /// The property's graph line colours while it is selected — one per axis,
  /// so Position reads as its x and y strokes (docs/07 §5). The label takes
  /// the first; a multi-axis row shows one dot per axis beside it.
  final List<Color>? graphColours;

  /// Lay the row out as the Effect controls panel's two columns — name left,
  /// axes left-aligned in the rest. Ignored when [valueColumn] is set.
  final bool twoColumn;

  /// The group this row came out of, drawn before its name on a **flat
  /// sheet**: the dope sheet lists `Transform · Position`, where the
  /// fold-out draws `Position` under the Transform twirl. Null everywhere the
  /// row sits inside its own group.
  final String? nameGroup;

  final Widget Function(Widget swatch)? control;

  const TransformRowFrb({
    super.key,
    required this.comp,
    required this.layer,
    this.artwork,
    this.placement,
    required this.transform,
    required this.group,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.keyPrefix = 'tf',
    this.rowHeight,
    this.rowPadding = const EdgeInsets.symmetric(vertical: 2),
    this.valueColumn,
    this.onLabelTap,
    this.graphColours,
    this.twoColumn = false,
    this.nameGroup,
    this.control,
  });

  @override
  State<TransformRowFrb> createState() => _TransformRowFrbState();
}

class _TransformRowFrbState extends State<TransformRowFrb> {
  /// The transform being dragged, held only for the length of one drag, so the
  /// preview renders the other ten properties as the document has them.
  BridgeTransform? _staged;

  /// The swatch's and the expression box's staged edit, shown and heard on
  /// each change and written once when it is picked or committed.
  final PreviewThrottle _throttle = PreviewThrottle();
  final StagedEdit _colours = StagedEdit();


  /// A linked row's ratio of each other axis to x, taken once per gesture.
  /// Once, because re-reading it every tick would read the value the tick
  /// before had just written — the ratio would hold trivially and the link
  /// would do nothing — and because sampling costs a crossing the drag does
  /// not need to pay sixty times a second.
  final Map<BridgeTransformProp, double> _linkRatios = {};

  /// The partner axis's value for `value` on the leading one, holding the
  /// ratio the axes already had. A leading axis sitting at zero has no ratio to
  /// keep, so the partner simply matches it.
  double _linked(BridgeTransformProp lead, BridgeTransformProp partner,
      double value, int frame) {
    final ratio = _linkRatios[partner] ??= () {
      final time = timeOfFrame(widget.comp, frame);
      final x = sampledScalar(read(widget.transform, lead), time);
      final y = sampledScalar(read(widget.transform, partner), time);
      return x == 0 ? 1.0 : y / x;
    }();
    return value * ratio;
  }

  BridgeScalar _linkedScalar(BridgeTransformProp lead,
      BridgeTransformProp partner, BridgeScalar next, double value, int frame) {
    final was = read(widget.transform, lead);
    final own = read(widget.transform, partner);
    if (was is BridgeScalar_Keyframed != own is BridgeScalar_Keyframed &&
        was is! BridgeScalar_Expression &&
        own is! BridgeScalar_Expression) {
      return linkedPartnerScalar(was, own, next);
    }
    final follows = _linked(lead, partner, value, frame);
    return next is BridgeScalar_Static
        ? BridgeScalar.static_(follows)
        : scalarWithValueAt(own, follows, widget.comp, frame);
  }

  /// Held rather than read through the context on the way past, because
  /// [dispose] needs it after the context is no longer a place to look things
  /// up — and the notifier itself outlives every row.
  ///
  /// Filled in [initState] rather than lazily: a row that is never dragged
  /// would otherwise run the lookup for the first time *in* [dispose], where
  /// the element is already being taken down and an ancestor lookup throws.
  late final LumitUiState _ui;

  ValueListenable<int> get _playhead => widget.artwork?.playhead ?? _ui.playheadFrame;

  String _graphPath(TransformGroup group) {
    if (widget.placement case final clip?) {
      return clip.transformPath(group.axes.first.prop);
    }
    final path = transformGroupPath(widget.layer.internallayerId.toString(), group);
    return widget.artwork?.placement.propertyPath(path) ?? path;
  }

  BridgeExpressionRow _expressionRow(BridgeTransformProp prop) =>
      switch (widget.placement) {
        final clip? => BridgeExpressionRow.effect(
          effect: clip.transformEffect ?? clip.id, param: clip.parameterOf(prop)!),
        null => BridgeExpressionRow.transform(prop),
      };

  void _edit(void Function(LayerReference) write) {
    if (widget.artwork case final artwork?) {
      artwork.edit(write);
    } else {
      write(widget.layer);
    }
  }

  void _setTransforms({required List<BridgeTransformProp> props,
      required List<BridgeScalar> values}) {
    final batch = ClipPropertyEdit.of(context);
    if ((batch, widget.artwork) case (final batch?, final source?)) {
      final owner = source.placement;
      PropertyChanges.run(source.layer, (draft) {
        for (final member in batch.members) {
          final target = member.artwork?.placement;
          if (target == null || member.row is! FoldTransformRow) PropertyChanges.refuse();
          final other = (member.row as FoldTransformRow).transform;
          final next = <BridgeScalar>[];
          for (final (i, prop) in props.indexed) {
            if (member.clip.id == batch.active.id) {
              next.add(values[i]);
              continue;
            }
            final original = read(other, prop);
            final value = batch.scalar(source.host, member.clip,
                owner.onProgrammeClock(read(widget.transform, prop)),
                owner.onProgrammeClock(values[i]), target.onProgrammeClock(original));
            if (value == null) break;
            next.add(target.onSourceClock(value, original));
          }
          if (next.length == props.length) {
            target.bind(draft).setTransforms(props: props, values: next);
          }
        }
        return true;
      }, scope: owner.scope);
      return;
    }
    if (batch == null || widget.placement == null) {
      _edit((layer) => layer.setTransforms(
          props: props, values: values, clip: widget.placement?.id));
      return;
    }
    asOneUndoStep(context.read<LumitState>().project, () {
      for (final member in batch.members) {
        if (member.row is! FoldTransformRow) continue;
        final other = (member.row as FoldTransformRow).transform;
        final next = <BridgeScalar>[];
        for (final (i, prop) in props.indexed) {
          final value = member.clip.id == widget.placement!.id ? values[i] :
              batch.scalar(widget.comp, member.clip, read(widget.transform, prop),
                  values[i], read(other, prop));
          if (value == null) break;
          next.add(value);
        }
        if (next.length == props.length) {
          member.layer.setTransforms(props: props, values: next, clip: member.clip.id);
        }
      }
    });
  }

  void _setTransform({required BridgeTransformProp prop, required BridgeScalar value}) =>
      _setTransforms(props: [prop], values: [value]);

  void _setAxisMode({required BridgeTransformPair pair, required BridgeAxisMode mode}) {
    final batch = ClipPropertyEdit.of(context);
    if ((batch, widget.artwork) case (final batch?, final source?)) {
      PropertyChanges.run(source.layer, (draft) {
        for (final member in batch.members) {
          final target = member.artwork?.placement;
          if (target == null) PropertyChanges.refuse();
          target.bind(draft).setAxisMode(pair: pair, mode: mode);
        }
        return true;
      }, scope: source.placement.scope);
      return;
    }
    if (batch == null || widget.placement == null) {
      _edit((layer) => layer.setAxisMode(pair: pair, mode: mode, clip: widget.placement?.id));
      return;
    }
    asOneUndoStep(context.read<LumitState>().project, () {
      for (final member in batch.members) {
        member.layer.setAxisMode(pair: pair, mode: mode, clip: member.clip.id);
      }
    });
  }

  void _setAfterEffectsOrder({required bool on_}) =>
      _edit((layer) => layer.setAfterEffectsOrder(on_: on_));

  void _writeTransforms({required List<BridgeTransformProp> props,
      required List<BridgeScalar> values}) {
    if (widget.placement != null) {
      _setTransforms(props: props, values: values);
    } else {
      _edit((layer) => writeTransforms(layer, widget.transform, props: props, values: values));
    }
  }

  void _preview(BridgeTransform value) {
    if (StageFan.current != null) return;
    _throttle.request(() => (widget.artwork?.host ?? widget.comp)
        .renderFrameWithTransformPreview(
          occurrence: widget.artwork?.placement.occurrence,
          frame: _ui.playheadFrame.value,
          scale: _ui.viewerScale,
          layer: widget.layer,
          transform: value,
        clip: widget.placement?.id,
        ));
  }

  @override
  void initState() {
    super.initState();
    _ui = Provider.of<LumitUiState>(context, listen: false);
  }

  /// Tell the Viewer's boxes what this drag is doing. The picture is already
  /// previewed at `staged`; without this the wireframe drawn from the document
  /// sits still until the drag is let go (see [LumitUiState.liveTransforms]).
  void _publishLive(BridgeTransform staged) {
    if (StageFan.current != null) return;
    _ui.liveTransforms.value = {widget.placement?.id ?? widget.layer.internallayerId: staged};
  }

  void _dropLive() {
    _clearLive();
    _linkRatios.clear();
    setState(() => _staged = null);
  }

  void _clearLive() {
    rowValueDrag.value = null;
    if (_ui.liveTransforms.value.isNotEmpty) {
      _ui.liveTransforms.value = const {};
    }
  }

  @override
  void dispose() {
    _throttle.cancel();
    _colours.cancel();
    // A drag cut short by the panel closing or the selection changing must not
    // leave the box frozen at a provisional value nothing will ever replace.
    // After the frame, not in it: dispose can run inside a build, and the
    // Viewer's boxes builder listens to this notifier — firing it mid-build
    // marks that builder dirty while it is building. The notifier belongs to
    // the shell, so it is safe to touch once this row has gone.
    final live = _ui.liveTransforms;
    if (live.value.isNotEmpty) {
      WidgetsBinding.instance
          .addPostFrameCallback((_) => live.value = const {});
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // The live playhead: an animated cell shows (and edits) the value under
    // the playhead, so it must follow a scrub rather than hold the frame the
    // panel last drew at.
    final playhead = _playhead;
    final id = widget.placement?.id ?? widget.layer.internallayerId;
    final child=ListenableBuilder(
      listenable: Listenable.merge(
          [playhead, _ui.liveTransforms, _ui.gizmoTransforms]),
      builder: (context, _) => _row(
          _staged ??
              _ui.liveTransforms.value[id] ??
              _ui.gizmoTransforms.value[id] ??
              widget.transform,
          widget.group,
          playhead.value),
    );
    if (!widget.twoColumn || widget.valueColumn != null) return child;
    return effectAnimationRows(context,child,_graphPath(widget.group),widget.comp,[
      for(final axis in widget.group.axes)
        widget.artwork?.placement.onProgrammeClock(read(widget.transform,axis.prop)) ?? read(widget.transform,axis.prop)
    ],widget.onSeek,widget.onChanged,colour:widget.group.colour);
  }

  Widget _row(BridgeTransform transform, TransformGroup group, int frame) {
    final t = ThemeScope.of(context).theme;
    final cells = group.colour ? group.axes.take(1).toList() : group.axes;
    final canLink = group.pair == BridgeTransformPair.scale && cells.length > 1;
    Widget gap(int index, double width) => canLink && index == 1
        ? AxisLinkButton(
            key: ValueKey('${widget.keyPrefix}-scale-link'),
            linked: group.isLinked,
            onToggle: () {
              _setAxisMode(pair: BridgeTransformPair.scale, mode: group.isLinked
                  ? BridgeAxisMode.combined : BridgeAxisMode.linked);
              widget.onChanged();
            })
        : SizedBox(width: width);
    // One stopwatch, every axis in the row — and one undo step, because
    // `setTransforms` commits them as a batch.
    final keyframes = KeyframeControlsFrb(
      scalars: [for (final axis in group.axes) read(transform, axis.prop)],
      // Alt+click: the expression editor, on a picked axis where several.
      onExpression: () => _altExpression(group, cells, transform),
      comp: widget.comp,
      onSeek: widget.onSeek,
      playheadOverride: widget.artwork?.playhead,
      steps: widget.artwork?.canSeek ?? true,
      rowKey: '${widget.keyPrefix}-${group.axes.first.prop.name}',
      // The Effect controls panel's fixed columns; the Timeline's
      // fold-out draws the same rows against its own column group and keeps
      // the loose layout.
      fixedColumns: widget.twoColumn && widget.valueColumn == null,
      navigatorApart: widget.valueColumn != null,
      // An Orientation keys the turn shown, not each angle off its own curve.
      valuesAt: _isOrientation(group.axes.first.prop)
          ? (time) {
              final d = transform.depth;
              final o = d == null
                  ? null
                  : sampledOrientation(
                      d.orientationX, d.orientationY, d.orientationZ, time);
              return o == null ? null : [o.$1, o.$2, o.$3];
            }
          : group.colour &&
                  !group.axes.any((axis) =>
                      read(transform, axis.prop) is BridgeScalar_Expression)
              ? (time) => _colourAt(transform, group, time)
              : null,
      blended: group.colour,
      onWrite: (next) {
        _setTransforms(
          props: [for (final axis in group.axes) axis.prop],
          values: next,
        );
        setState(() => _staged = null);
        widget.onChanged();
      },
    );

    final menu = _menu(group, keyframes, cells, transform);
    Widget name(double lit) => GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: widget.onLabelTap,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          propertyLabel(t, widget.nameGroup, Text(
              t.propertyCase(group.label),
              style: widget.graphColours?.isNotEmpty ?? false
                  ? t.body.copyWith(color: widget.graphColours!.first)
                  : t.body.copyWith(
                      color: Color.lerp(
                          fxNameRest(context, t,
                              quiet: widget.valueColumn != null),
                          t.textPrimary,
                          lit)),
              overflow: TextOverflow.ellipsis,
            )),
          ControlMark(
              transformControlRow(widget.layer.internallayerId, group)),
          if (widget.artwork == null)
            ReactionMark(
              key: ValueKey<String>(
                  '${widget.keyPrefix}-reacts-${group.axes.first.prop.name}'),
              layer: _reactsOn,
              params: [
                for (final (_, rows)
                    in _reactionRows([for (final a in group.axes) a.prop]))
                  ...rows,
              ],
            ),
          if ((widget.graphColours?.length ?? 0) > 1)
            for (final colour in widget.graphColours!)
              Padding(
                padding: const EdgeInsetsDirectional.only(start: 3),
                child: Container(
                  width: 5,
                  height: 5,
                  decoration: BoxDecoration(
                    color: colour,
                    borderRadius: BorderRadius.circular(ShapeTokens.stadium),
                  ),
                ),
              ),
        ],
      ),
    );
    final label = widget.onLabelTap == null
        ? name(0)
        : HoverMark(builder: (context, lit) => name(lit));

    if (widget.twoColumn && widget.valueColumn == null) {
      // No padding of its own: the Effect controls panel gives every row the
      // same fixed height ([fxRowHeight]), and padding on top of that would
      // eat into the room the controls sit in.
      final row = fxTwoColumnRow(
        context: context,
        name: label,
        keyframeControls: keyframes,
        lane: widget.artwork == null ? FxKeyLane(
          rowKey: keyframes.rowKey,
          scalars: keyframes.scalars,
          onWrite: keyframes.onWrite,
        ) : widget.artwork!.lane(keyframes.rowKey, keyframes.scalars, keyframes.onWrite),
        control: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (var i = 0; i < cells.length; i++) ...[
              if (i > 0) gap(i, 6),
              // Flexible so an expression's field gives way in a narrow
              // panel; a fixed-width value box ignores the loose constraint.
              Flexible(child: _cell(transform, cells[i], frame, group: group)),
            ],
          ],
        ),
        trailing: _linkMark(group, transform),
        controlNeeds:
            cells.length * valueCellWidth + (cells.length - 1) * 6 + (canLink ? 12 : 0),
      );
      final height = widget.rowHeight;
      return LinkDrop(
        ref: (link) => _linkRef(link, group, cells),
        child: ParamRowMenu(
          menu: menu,
          child: height == null ? row : SizedBox(height: height, child: row),
        ),
      );
    }

    // The Timeline's fold: the link mark ends the name, so the value boxes
    // stay where the columns above put them.
    final mark =
        widget.valueColumn == null ? null : _linkMark(group, transform);
    final words = cells
        .any((axis) => read(transform, axis.prop) is BridgeScalar_Expression);
    final row = Padding(
      padding: widget.rowPadding,
      child: Row(
        children: [
          keyframes,
          const SizedBox(width: 4),
          Expanded(child: label),
          if (widget.valueColumn != null)
            if (keyframes.trailingNavigator case final nav?) nav,
          if (mark != null) mark,
          if (widget.valueColumn case final col?) ...[
            SizedBox(
              width: _valueAreaWidth(col, cells.length, words),
              child: Row(
                children: [
                  for (var i = 0; i < cells.length; i++) ...[
                    if (i > 0) gap(i, 4),
                    Expanded(
                        child: _cell(transform, cells[i], frame,
                            fixed: false, group: group)),
                  ],
                ],
              ),
            ),
            SizedBox(
                width: col.width +
                    col.rightInset -
                    _valueAreaWidth(col, cells.length, words)),
          ] else
            for (final (i, axis) in cells.indexed) ...[
              gap(i, 6),
              Flexible(child: _cell(transform, axis, frame, group: group)),
            ],
        ],
      ),
    );
    final height = widget.rowHeight;
    final menued = ParamRowMenu(
      menu: menu,
      child: height == null ? row : SizedBox(height: height, child: row),
    );
    if (widget.valueColumn == null) return menued;
    return LinkDrop(
      ref: (link) => _linkRef(link, group, cells),
      child: FxRowHoverRegion(child: menued),
    );
  }

  /// How much room the row's value boxes take in the Timeline's fold-out.
  ///
  /// **The Modes column is a minimum, not a cage.** Every box asks for
  /// [valueCellWidth], and an expression, which is words, fills the column.
  /// A row of more than one
  /// **runs on to the right** rather than squeezing — into room a property row
  /// has going spare anyway, since it draws no matte, no blend and no parent
  /// under those columns. Half the column each is narrower than a value well
  /// can hold `100.0%`, and the unit drops to a second line inside a lane one
  /// line tall.
  ///
  /// Capped at what the outline actually holds ([ValueColumn.rightInset] is
  /// everything to the right of the Modes column), so a narrow outline gives
  /// back the squeeze rather than pushing the boxes off the panel.
  double _valueAreaWidth(ValueColumn col, int cells, bool words) {
    final wanted = cells * valueCellWidth + (cells - 1) * 4 +
        (widget.group.pair == BridgeTransformPair.scale && cells > 1 ? 14 : 0);
    return math.min(
        words ? math.max(wanted, col.width) : wanted, col.width + col.rightInset);
  }

  Widget _cell(BridgeTransform transform, TransformAxis axis, int frame,
      {bool fixed = true, required TransformGroup group}) {
    if (group.colour) {
      final swatch = _swatch(transform, group, frame);
      return widget.control?.call(swatch) ?? swatch;
    }
    final scalar = read(transform, axis.prop).baseCurve;
    final partners = [
      if (group.isLinked)
        for (final other in group.axes)
          if (other.prop != axis.prop) other.prop
    ];

    // An animated property stays editable (docs/07 §4.3): the field shows the
    // value under the playhead, and a change writes it into the key sitting
    // there — or plants a new one — never flattening the curve.

    // No Flexible of its own: two of the three call sites place the cell
    // straight into a Row and wrap it themselves, and the third wraps it in
    // Expanded — a Flexible here fought that Expanded over the same slot and
    // took the whole Reveal fold down with a ParentDataWidget error.
    if (scalar case BridgeScalar_Expression scalar) {
      return EffectParamRowExpression(
          value: scalar,
          row: _expressionRow(axis.prop),
          decimals: axis.decimals,
          onRemove: () => _unexpress(group, axis.prop),
          onConvert: (draft) => _expressionToKeys(group, axis.prop, draft),
          set: (value) => _commitExpressions(_along(group, axis.prop),
              (value as BridgeEffectValue_Float).field0),
          setLive: (value) => _liveExpression(_along(group, axis.prop),
              (value as BridgeEffectValue_Float).field0),
          comp: widget.comp,
          frame: frame,
          layer: widget.layer);
    }

    // A rotation shows its whole turns beside its degrees (docs/07 §6.1): 30°
    // and 390° are the same picture but not the same animation, and a single
    // box cannot say which of the two a key holds. The value written is still
    // the one angle — see `TurnsAndDegreesField`.
    final isRotation = axis.suffix == '°' && axis.turns;

    if (scalar is! BridgeScalar_Keyframed) {
      final static_ = (scalar as BridgeScalar_Static).field0;
      if (isRotation) {
        return TurnsAndDegreesField(
          keyName: '${widget.keyPrefix}-${axis.prop.name}',
          degrees: static_,
          onChanged: (v) => _live(axis.prop, v),
          onCommit: (v) => _commit(axis.prop, v),
          onStage: (v) => _writeStatic(axis.prop, v),
          onCancel: _dropLive,
          setExpression: () => _seedExpression(group, axis.prop),
        );
      }
      return SizedBox(
        width: fixed ? valueCellWidth : null,
        child: DragValueField(
          key: ValueKey<String>('${widget.keyPrefix}-${axis.prop.name}'),
          value: static_,
          min: axis.min,
          max: axis.max,
          speed: axis.speed,
          decimals: axis.decimals,
          suffix: axis.suffix,
          onChanged: (v) => _commit(axis.prop, v.toDouble(), partners, frame),
          onChangeStart: () => _staged = transform,
          onChangeLive: (v) => _live(axis.prop, v.toDouble(), partners, frame),
          onChangeEnd: (v) =>
              _commit(axis.prop, v.toDouble(), partners, frame),
          onStage: (v) =>
              _writeStatic(axis.prop, v.toDouble(), partners, frame),
          onDragCancel: _dropLive,
          setExpression: () => _seedExpression(group, axis.prop),
        ),
      );
    }

    final time = timeOfFrame(widget.comp, frame);
    var sampled = sampledScalar(scalar, time);
    // An Orientation turns from key to key as one, so its angles read off
    // that turn rather than each off its own curve.
    if (transform.depth case final d? when _isOrientation(axis.prop)) {
      final o = sampledOrientation(
          d.orientationX, d.orientationY, d.orientationZ, time);
      if (o != null) {
        sampled = switch (axis.prop) {
          BridgeTransformProp.orientationX => o.$1,
          BridgeTransformProp.orientationY => o.$2,
          _ => o.$3,
        };
      }
    }
    // A keyed rotation previews the curve the release will write, as the
    // other keyed rows do, and the release commits one op: the key at the
    // playhead updated or planted.
    if (isRotation) {
      return TurnsAndDegreesField(
        keyName: '${widget.keyPrefix}-${axis.prop.name}',
        degrees: sampled,
        onChanged: (v) => _liveKeyed(axis.prop, scalar, v, frame, partners),
        onCommit: (v) => _commitKeyed(axis.prop, scalar, v, frame, partners,
            _keyMates(group, axis)),
        onStage: (v) => _writeKeyed(axis.prop, scalar, v, frame, partners,
            _keyMates(group, axis)),
        onCancel: _dropLive,
      );
    }
    return SizedBox(
      width: fixed ? valueCellWidth : null,
      child: KeyedValueField(
        fieldKey: ValueKey<String>('${widget.keyPrefix}-${axis.prop.name}'),
        value: sampled,
        min: axis.min,
        max: axis.max,
        speed: axis.speed,
        decimals: axis.decimals,
        suffix: axis.suffix,
        onCommit: (v) => _commitKeyed(axis.prop, scalar, v, frame, partners,
            _keyMates(group, axis)),
        onLive: (v) => _liveKeyed(axis.prop, scalar, v, frame, partners),
        onStage: (v) => _writeKeyed(axis.prop, scalar, v, frame, partners,
            _keyMates(group, axis)),
        onStart: () => _keyOnDragStart(
            axis.prop, scalar, sampled, frame, _keyMates(group, axis)),
        onEnd: _clearLive,
      ),
    );
  }

  /// A colour row's one cell: a swatch showing the colour under the playhead,
  /// which writes all three channels as one step, into the keys at the
  /// playhead when they are animated.
  List<double> _colourAt(
          BridgeTransform transform, TransformGroup group, BridgeRational time) =>
      sampledColour(
              BridgeColour(
                  r: read(transform, group.axes[0].prop).baseCurve,
                  g: read(transform, group.axes[1].prop).baseCurve,
                  b: read(transform, group.axes[2].prop).baseCurve,
                  a: const BridgeScalar.static_(1)),
              time,
              widget.layer)
          .sublist(0, 3);

  Widget _swatch(BridgeTransform transform, TransformGroup group, int frame) {
    final time = timeOfFrame(widget.comp, frame);
    final rgb = _colourAt(transform, group, time);
    List<BridgeScalar> values(PickedColour p) => [
          for (final (i, v) in [p.r, p.g, p.b].indexed)
            scalarWithValueAt(
                read(transform, group.axes[i].prop), v, widget.comp, frame),
        ];
    final exact = PickedColour(rgb[0], rgb[1], rgb[2]);
    return Align(
      alignment: AlignmentDirectional.centerStart,
      child: ColourSwatchButton(
        key: ValueKey<String>(
            '${widget.keyPrefix}-${group.axes.first.prop.name}'),
        linked: widget.artwork == null &&
            colourLinked(
                context,
                widget.layer,
                widget.layer.internallayerId,
                switch (group.axes.first.prop) {
                  BridgeTransformProp.lightColourR => 'light',
                  BridgeTransformProp.hazeColourR => 'haze',
                  _ => 'fill',
                }),
        colour: exact.clipped,
        // The exact numbers, so an over-white light or an imported value is
        // not rounded to what a screen shows.
        initial: exact,
        linear: true,
        resetTo: group.control == BridgeRowKind.textFill
            ? const PickedColour(1, 1, 1)
            : null,
        scale: ColourScale.unit,
        max: 64,
        onPreview: (p) {
          if (StageFan.current != null) {
            _colours.tick(
                context.read<LumitState>().project,
                () => _setTransforms(
                      props: [for (final axis in group.axes) axis.prop],
                      values: values(p),
                    ));
            return;
          }
          var staged = transform;
          for (final (i, v) in values(p).indexed) {
            staged = writeScalar(staged, group.axes[i].prop, v);
          }

          _preview(staged);
        },
        onPicked: (p) {
          _throttle.cancel();
          _setTransforms(
            props: [for (final axis in group.axes) axis.prop],
            values: values(p),
          );
          _colours.cancel();
          widget.onChanged();
        },
      ),
    );
  }

  /// The playhead has no key on this property and a drag is starting, so one is
  /// planted there holding the value already showing. Nothing moves —
  /// it is the same value — and the drag then has a key to carry, which is what
  /// makes it visible in the graph as it goes rather than only on release.
  /// Returns whether it planted one.
  bool _keyOnDragStart(BridgeTransformProp prop, BridgeScalar scalar,
      double value, int frame, List<BridgeTransformProp> mates) {
    if (widget.artwork?.shared == true || scalar is! BridgeScalar_Keyframed) return false;
    final props = <BridgeTransformProp>[];
    final values = <BridgeScalar>[];
    if (keysOnFrame(widget.comp, scalar.field0, frame).isEmpty) {
      props.add(prop);
      values.add(scalarWithValueAt(scalar, value, widget.comp, frame));
    }
    final (mateProps, mateValues) = _mateKeys(mates, frame);
    props.addAll(mateProps);
    values.addAll(mateValues);
    if (props.isEmpty) return false;
    _setTransforms(props: props, values: values);
    widget.onChanged();
    return true;
  }

  /// The other axes of a row whose axes are shown together but move on their
  /// own (Position with Separate dimensions off): a key planted on one is
  /// planted on all, so the row's axes stay keyed together. None for a linked
  /// row, whose partners are written anyway, or a one-axis row.
  List<BridgeTransformProp> _keyMates(
          TransformGroup group, TransformAxis axis) =>
      [
        if (!group.isLinked)
          for (final other in group.axes)
            if (other.prop != axis.prop) other.prop
      ];

  /// For each keyed mate with no key at [frame], a key there holding the
  /// value it already shows: nothing moves, the row's axes stay keyed at the
  /// same times.
  (List<BridgeTransformProp>, List<BridgeScalar>) _mateKeys(
      List<BridgeTransformProp> mates, int frame) {
    final props = <BridgeTransformProp>[];
    final values = <BridgeScalar>[];
    final time = timeOfFrame(widget.comp, frame);
    for (final mate in mates) {
      final s = read(widget.transform, mate);
      if (s is! BridgeScalar_Keyframed) continue;
      if (keysOnFrame(widget.comp, s.field0, frame).isNotEmpty) continue;
      props.add(mate);
      final shown = _shownAt(mate, time);
      values.add(BridgeScalar.keyframed([
        for (final k in keysWithKeyOnCurve(s.field0, time))
          k.time == time
              ? BridgeKeyframe(
                  time: time,
                  value: shown,
                  interpIn: k.interpIn,
                  interpOut: k.interpOut)
              : k,
      ]));
    }
    return (props, values);
  }

  /// The number [prop]'s row shows at [time]: the three angles of an
  /// Orientation turn together between keys, so each is read off that turn.
  double _shownAt(BridgeTransformProp prop, BridgeRational time) {
    final d = widget.transform.depth;
    final turn = switch (prop) {
      BridgeTransformProp.orientationX ||
      BridgeTransformProp.orientationY ||
      BridgeTransformProp.orientationZ =>
        d == null
            ? null
            : sampledOrientation(
                d.orientationX, d.orientationY, d.orientationZ, time),
      _ => null,
    };
    if (turn == null) return sampledScalar(read(widget.transform, prop), time);
    return switch (prop) {
      BridgeTransformProp.orientationX => turn.$1,
      BridgeTransformProp.orientationY => turn.$2,
      _ => turn.$3,
    };
  }

  /// A tick of a drag on an *animated* property: render the curve the release
  /// will write — the key at the playhead moved, or a linear one planted there
  /// — without writing it. The same patched-clone door a static drag
  /// uses, carrying a whole animation instead of one number.
  void _liveKeyed(BridgeTransformProp prop, BridgeScalar scalar, double value,
      int frame, List<BridgeTransformProp> partners) {
    final written = scalarWithValueAt(scalar, value, widget.comp, frame);
    rowValueDrag.value = RowValueDrag(
      layer: widget.layer.internallayerId.toString(),
      prop: widget.placement == null ? prop.name : null,
      effectId: (widget.placement?.transformEffect ?? widget.placement?.id)?.toString(),
      paramId: widget.placement?.parameterOf(prop),
      frame: frame,
      value: value,
      keys: (written as BridgeScalar_Keyframed).field0,
    );
    var staged = writeScalar(widget.transform, prop, written);
    // A linked row previews every axis, or the release would move the
    // picture one last time on a drag that looked finished.
    for (final partner in partners) {
      staged = writeScalar(
        staged,
        partner,
        _linkedScalar(prop, partner, written, value, frame),
      );
    }
    // The provisional truth, for anything drawing this layer. A keyed property
    // draws no box today — the boxes want a static value and this one is a
    // curve — so this changes nothing on screen yet; it is published because
    // the contract is "what the drag is doing", not "what the box can use".
    _publishLive(staged);

    _preview(staged);
  }

  /// Write `value` into the animated property's key at `frame` (or plant one
  /// there) — one op, one undo step. A linked row writes its partner
  /// axis in the same breath, and `setTransforms` batches the pair so it stays
  /// one step.
  void _commitKeyed(BridgeTransformProp prop, BridgeScalar scalar, double value,
      int frame, List<BridgeTransformProp> partners,
      [List<BridgeTransformProp> mates = const []]) {
    // The write is the last word: a held preview tick after it would put the
    // provisional picture back, and the graph reads the document again.
    _clearLive();
    _writeKeyed(prop, scalar, value, frame, partners, mates);
    _throttle.cancel();
    _linkRatios.clear();
    widget.onChanged();
  }

  void _writeKeyed(BridgeTransformProp prop, BridgeScalar scalar, double value,
      int frame, List<BridgeTransformProp> partners,
      [List<BridgeTransformProp> mates = const []]) {
    final written = scalarWithValueAt(scalar, value, widget.comp, frame);
    final (mateProps, mateValues) = _mateKeys(mates, frame);
    if (mateProps.isNotEmpty) {
      _setTransforms(
          props: [prop, ...mateProps], values: [written, ...mateValues]);
    } else if (partners.isEmpty) {
      _setTransform(prop: prop, value: written);
    } else {
      _setTransforms(props: [
        prop,
        ...partners
      ], values: [
        written,
        for (final partner in partners)
          _linkedScalar(prop, partner, written, value, frame),
      ]);
    }
  }

  void _live(BridgeTransformProp prop, double value,
      [List<BridgeTransformProp> partners = const [], int frame = 0]) {
    var staged = write(_staged ?? widget.transform, prop, value);
    for (final partner in partners) {
      staged = writeScalar(staged, partner,
          _linkedScalar(prop, partner, BridgeScalar.static_(value), value, frame));
    }
    setState(() => _staged = staged);
    // The wireframe follows the picture: both are drawn from this value until
    // the drag is let go.
    _publishLive(staged);

    _preview(_staged ?? staged);
  }

  void _liveExpression(List<BridgeTransformProp> props, BridgeScalar value) {
    var staged = _staged ?? widget.transform;
    for (final prop in props) {
      staged = writeScalar(staged, prop, value);
    }
    setState(() => _staged = staged);
    _publishLive(staged);

    _preview(_staged ?? staged);
  }

  List<BridgeTransformProp> _along(
      TransformGroup group, BridgeTransformProp prop) {
    final props = [for (final axis in group.axes) axis.prop];
    return group.isLinked && prop == props.first ? props : [prop];
  }

  /// Seeded with the number showing, so turning one on moves nothing.
  void _seedExpression(TransformGroup group, BridgeTransformProp prop) {
    final time = timeOfFrame(widget.comp, _playhead.value);
    final language = newExpressionLanguage(context);
    final targets = _along(group, prop);
    final values = [
      for (final q in targets)
        BridgeScalar.expression(_shownAt(q, time).toString(), language),
    ];
    _writeExpressions(targets, values);
  }

  void _unexpress(TransformGroup group, BridgeTransformProp p) {
    final targets = _along(group, p);
    final time = timeOfFrame(widget.comp, _playhead.value);
    final values = [
      for (final q in targets)
        switch (read(widget.transform, q).baseCurve) {
          final BridgeScalar_Expression e => expressionTakenOff(
              e,
              sampleScalarWithContext(
                  scalar: e,
                  time: time,
                  layer: widget.layer,
                  row: _expressionRow(q))),
          final other => other,
        },
    ];
    if (values case [BridgeScalar_Static(:final field0)]) {
      _commit(p, field0);
      return;
    }
    _writeExpressions(targets, values);
  }

  void _expressionToKeys(TransformGroup group, BridgeTransformProp prop,
      BridgeScalar_Expression expression) {
    final targets = _along(group, prop);
    final values = [
      for (final q in targets)
        if (axisAsKeys(
                read(widget.transform, q).baseCurve,
                read(widget.transform, prop).baseCurve,
                expression,
                (e) => expressionAsKeys(_ui,
                    expression: e,
                    comp: widget.comp,
                    layer: widget.layer,
                    held: read(widget.transform, q).baseCurve,
                    row: _expressionRow(q)))
            case final keys?)
          keys,
    ];
    if (values.length == targets.length) {
      _writeExpressions(targets, values);
    }
  }

  /// Release, or a typed value: one op for the one property that changed — or,
  /// on a linked row, one batch for the pair, which is still one step.
  void _commit(BridgeTransformProp prop, double value,
      [List<BridgeTransformProp> partners = const [], int frame = 0]) {
    _clearLive();
    _writeStatic(prop, value, partners, frame);
    _throttle.cancel();
    _linkRatios.clear();
    setState(() => _staged = null);
    widget.onChanged();
  }

  void _writeStatic(BridgeTransformProp prop, double value,
      [List<BridgeTransformProp> partners = const [], int frame = 0]) {
    if (partners.isEmpty) {
      _setTransform(prop: prop, value: BridgeScalar.static_(value));
    } else {
      _setTransforms(props: [
        prop,
        ...partners
      ], values: [
        BridgeScalar.static_(value),
        for (final partner in partners)
          _linkedScalar(
              prop, partner, BridgeScalar.static_(value), value, frame),
      ]);
    }
  }

  /// The row's axis menu: tell the pair's axes apart, or put them back
  /// together. Scale carries the link as well, because a scale that has stopped
  /// being proportional is nearly always a mistake — so it is a state you leave
  /// on purpose rather than one you fall out of.
  ///
  /// Every entry commits one op or one batch, so each is one undo step.
  List<Widget> _ownRows(TransformGroup group, VoidCallback close) {
    final pair = group.pair;
    if (pair == null) return _orderRows(close);
    final separated = group.mode == BridgeAxisMode.separated;
    void set(BridgeAxisMode mode) {
      close();
      _setAxisMode(pair: pair, mode: mode);
      widget.onChanged();
    }

    return [
      if (pair == BridgeTransformPair.scale && !separated)
        MenuRow(
          key: ValueKey<String>('${widget.keyPrefix}-axis-link'),
          onPressed: () => set(group.mode == BridgeAxisMode.linked
              ? BridgeAxisMode.combined
              : BridgeAxisMode.linked),
          child: MenuLabel(group.mode == BridgeAxisMode.linked
              ? l10n.transformUnlinkAxes
              : l10n.transformLinkAxes),
        ),
      MenuRow(
        key: ValueKey<String>('${widget.keyPrefix}-axis-separate'),
        onPressed: () => set(separated
            ? (pair == BridgeTransformPair.scale
                ? BridgeAxisMode.linked
                : BridgeAxisMode.combined)
            : BridgeAxisMode.separated),
        child: MenuLabel(separated
            ? l10n.transformCombineAxes
            : l10n.transformSeparateAxes),
      ),
    ];
  }

  ParamMenu _menu(TransformGroup group, KeyframeControlsFrb keys,
      List<TransformAxis> cells, BridgeTransform transform) {
    final props = [for (final axis in group.axes) axis.prop];
    final defaults = [for (final p in props) _defaultOf(p)];
    final canDefault = defaults.every((d) => d != null);
    // Position and the Anchor go back where the Layer menu's Reset puts them,
    // worked out on the press. A camera or a light was placed, so has none.
    final placed = canDefault || group.control != BridgeRowKind.transform
        ? null
        : widget.artwork?.placement.entry ?? _ui.model.heldLayers
            .where((e) =>
                e.layer.internallayerId == widget.layer.internallayerId &&
                e.info.kind != BridgeLayerKind.camera &&
                e.info.kind != BridgeLayerKind.light)
            .firstOrNull;
    final playhead = _playhead;
    double shown(BridgeTransformProp p) =>
        _shownAt(p, timeOfFrame(widget.comp, playhead.value));
    final expression = [
      for (final p in props)
        if (read(widget.transform, p).baseCurve is BridgeScalar_Expression) p,
    ];
    // A linked row's axes take one expression together, so its menu speaks of
    // the lead's and writes to them all.
    final picked = group.isLinked && expression.contains(props.first)
        ? [props.first]
        : expression;
    void writeAll(List<double> values) {
      _writeTransforms(
        props: props,
        values: [
          for (final (i, p) in props.indexed)
            scalarWithValueAt(read(widget.transform, p), values[i],
                widget.comp, playhead.value),
        ],
      );
      widget.onChanged();
    }

    return ParamMenu(
      control: switch (transformControlRow(widget.layer.internallayerId, group)) {
        final row? when widget.placement == null => ControlRow(widget.comp, row),
        _ => null,
      },
      linkTo: (link) => _linkRef(link, group, cells),
      linkFrom: _link(group, transform),
      own: group.pair != null || _turnsIn3d(group)
          ? (close) => _ownRows(group, close)
          : null,
      keys: expression.isEmpty ? keys : null,
      reset: canDefault
          ? () => ValueEditScope.through(context, true, () {
                _setTransforms(props: props, values: [
                  for (final d in defaults) BridgeScalar.static_(d!),
                ]);
                widget.onChanged();
              })
          : placed == null
              ? null
              : () {
                  final fresh = freshTransform(_ui, placed);
                  if (!props.every(fresh.containsKey)) return;
                  _writeTransforms(
                      props: props,
                      values: [
                        for (final p in props) BridgeScalar.static_(fresh[p]!),
                      ]);
                  widget.onChanged();
                },
      canReset: !canDefault ||
          [
            for (final (i, p) in props.indexed)
              read(widget.transform, p) is! BridgeScalar_Static ||
                  (shown(p) - defaults[i]!).abs() > 1e-5,
          ].any((differs) => differs),
      copy: () => copiedAxes([
            for (final p in props)
              expression.contains(p)
                  ? sampleScalarWithContext(
                      scalar: read(widget.transform, p),
                      time: timeOfFrame(widget.comp, playhead.value),
                      layer: widget.layer,
                      row: _expressionRow(p))
                  : shown(p),
          ]),
      paste: expression.isNotEmpty
          ? null
          : (text) {
              final n = pastedAxes(text, props.length);
              if (n != null) writeAll(n);
            },
      setExpression: (cells.length == 1 || group.isLinked) && expression.isEmpty && !group.colour
          ? () => _seedExpression(group, props.first)
          : null,
      axisExpressions: cells.length < 2 || group.colour || group.isLinked
          ? const []
          : [
              for (final (i, axis) in cells.indexed)
                if (!expression.contains(axis.prop))
                  (
                    axis: axisName(i),
                    set: () => _seedExpression(group, axis.prop)
                  ),
            ],
      removeExpression:
          picked.length != 1 ? null : () => _unexpress(group, picked.first),
      editExpression: picked.length != 1
          ? null
          : () {
              final prop = picked.first;
              final box = context.findRenderObject();
              if (box is! RenderBox || !box.attached) return;
              showExpressionEditor(
                context: context,
                over: box.localToGlobal(Offset.zero) & box.size,
                value: read(widget.transform, prop).baseCurve as BridgeScalar_Expression,
                comp: widget.comp,
                layer: widget.layer,
                row: _expressionRow(prop),
                decimals: cells.firstWhere((c) => c.prop == prop).decimals,
                onLive: (draft) => _liveExpression(_along(group, prop), draft),
                // Removed in the editor, it leaves what the menu's Remove does.
                onRemove: () => _unexpress(group, prop),
                onConvert: (draft) => _expressionToKeys(group, prop, draft),
                onCommit: (next) =>
                    _commitExpressions(_along(group, prop), next),
              );
            },
      convertExpression: picked.length != 1
          ? null
          : () => _expressionToKeys(group, picked.first,
              read(widget.transform, picked.first).baseCurve as BridgeScalar_Expression),
      graphPath: widget.artwork?.canSeek != false
          ? _graphPath(group)
          : null,
      // No socket on a transform, so Wiggle is written as an expression on
      // every axis of the row, as one op. A tenth of a turn for a rotation, a
      // tenth of the row's own range otherwise.
      drive: widget.artwork != null || group.colour
          ? null
          : DriveRow(
              layer: _reactsOn,
              moves: _drawsItself(context) ? _reactionRows(props) : const [],
              wiggle: expression.isNotEmpty || widget.placement != null
                  ? null
                  : () {
                final language = newExpressionLanguage(context);
                final amount = _turnsIn3d(group) ||
                        props.first == BridgeTransformProp.rotation
                    ? 36.0
                    : props.first == BridgeTransformProp.opacity ||
                            props.first == BridgeTransformProp.scaleX
                        ? 10.0
                        : 50.0;
                _throttle.cancel();
                _clearLive();
                _setTransforms(props: props, values: [
                  for (final (i, p) in props.indexed)
                    BridgeScalar.expression(
                        wiggleExpression(language, shown(p), amount, i),
                        language),
                ]);
                setState(() => _staged = null);
                widget.onChanged();
              },
            ),
    );
  }

  LayerReference get _reactsOn => switch (widget.placement) {
        final clip? => widget.layer.forGraph(clip.id),
        null => widget.layer,
      };

  bool _drawsItself(BuildContext context) {
    final entry = Provider.of<LumitUiState>(context, listen: false)
        .model
        .byId(widget.layer.internallayerId);
    return entry != null &&
        !const {
          BridgeLayerKind.camera,
          BridgeLayerKind.light,
          BridgeLayerKind.nullLayer,
          BridgeLayerKind.audio,
          BridgeLayerKind.bus,
        }.contains(entry.info.kind);
  }

  static List<(String, List<String>)> _reactionRows(
          List<BridgeTransformProp> props) =>
      switch (props) {
        [BridgeTransformProp.positionX] => [('', ['position_x'])],
        [BridgeTransformProp.positionY] => [('', ['position_y'])],
        [BridgeTransformProp.positionX, BridgeTransformProp.positionY, ...] => [
            (axisName(0), ['position_x']),
            (axisName(1), ['position_y']),
          ],
        [BridgeTransformProp.scaleX] => [('', ['scale_x'])],
        [BridgeTransformProp.scaleY] => [('', ['scale_y'])],
        [BridgeTransformProp.scaleX, BridgeTransformProp.scaleY, ...] => [
            ('', ['scale_x', 'scale_y']),
          ],
        [BridgeTransformProp.rotation, ...] => [('', ['rotation'])],
        [BridgeTransformProp.opacity] => [('', ['opacity'])],
        _ => const [],
      };

  /// What [prop] goes back to, where there is one value for every layer: the
  /// rest depend on the layer's source.
  double? _defaultOf(BridgeTransformProp prop) =>
      placementDefault(widget.placement, prop) ?? switch (prop) {
        BridgeTransformProp.scaleX ||
        BridgeTransformProp.scaleY ||
        BridgeTransformProp.scaleZ ||
        BridgeTransformProp.opacity ||
        BridgeTransformProp.ambient ||
        BridgeTransformProp.metal =>
          100,
        BridgeTransformProp.diffuse || BridgeTransformProp.specular => 50,
        BridgeTransformProp.shininess => 5,
        BridgeTransformProp.grazingColourR ||
        BridgeTransformProp.grazingColourG ||
        BridgeTransformProp.grazingColourB =>
          1,
        BridgeTransformProp.rotation ||
        BridgeTransformProp.rotationX ||
        BridgeTransformProp.rotationY ||
        BridgeTransformProp.positionZ ||
        BridgeTransformProp.orientationX ||
        BridgeTransformProp.orientationY ||
        BridgeTransformProp.orientationZ ||
        BridgeTransformProp.lightTransmission ||
        BridgeTransformProp.reflection ||
        BridgeTransformProp.grazing =>
          0,
        _ => null,
      };

  bool _turnsIn3d(TransformGroup group) =>
      widget.transform.depth != null &&
      const {
        BridgeTransformProp.rotation,
        BridgeTransformProp.rotationX,
        BridgeTransformProp.rotationY,
      }.contains(group.axes.first.prop);

  /// The rotation rows' own row: the rotation order, ticked while the layer
  /// turns in it. A change keeps the pose and is one undo step.
  List<Widget> _orderRows(VoidCallback close) {
    if (widget.placement != null) return const [];
    final on = widget.transform.depth?.afterEffectsOrder ?? false;
    return [
      MenuRow(
        key: ValueKey<String>('${widget.keyPrefix}-rotation-order'),
        onPressed: () {
          close();
          try {
            _setAfterEffectsOrder(on_: !on);
          } catch (_) {
            // An expression drives a rotation, so there is no pose to keep.
            Provider.of<LumitState>(context, listen: false)
                .postNotice(l10n.rotationOrderNeedsNumbers);
            return;
          }
          widget.onChanged();
        },
        child: MenuLabel(l10n.transformAfterEffectsOrder, ticked: on),
      ),
    ];
  }

  /// What this row is to an expression written elsewhere: one property, or
  /// the whole pair for a row of two.
  PropertyRef? _linkRef(
      PropertyLink link, TransformGroup group, List<TransformAxis> cells) {
    final at = widget.layer.internallayerId;
    if (widget.artwork != null || widget.placement != null ||
        group.colour || cells.any((c) => link.from.contains((at, c.prop)))) {
      return null;
    }
    final name = _ui.model.byId(at)?.info.name;
    if (name == null) return null;
    return PropertyRef.transform(
      name,
      cells.first.prop,
      whole: cells.length > 1,
      sameLayer: link.layer == widget.layer.internallayerId,
    );
  }

  /// The mark a link is dragged from: the reference lands on every axis of
  /// the row as one op, and the editor opens on the first.
  Widget? _linkMark(TransformGroup group, BridgeTransform transform) {
    final link = _link(group, transform);
    return link == null
        ? null
        : LinkMark(name: engineLabel(group.label), link: link);
  }

  PropertyLink? _link(TransformGroup group, BridgeTransform transform) {
    final props = [for (final axis in group.axes) axis.prop];
    if (widget.artwork != null || widget.placement != null || group.colour ||
        props.any((p) => read(transform, p) is BridgeScalar_Expression)) {
      return null;
    }
    return PropertyLink(
      layer: widget.layer.internallayerId,
      from: {for (final p in props) (widget.layer.internallayerId, p)},
      write: (text, language) {
        _throttle.cancel();
        _clearLive();
        noteSetExpression(select: false);
        _setTransforms(props: props, values: [
          for (final _ in props) BridgeScalar.expression(text, language),
        ]);
        setState(() => _staged = null);
        widget.onChanged();
      },
    );
  }

  /// Alt+click on the stopwatch: the expression editor, on the row's one
  /// axis or on the axis picked from a small menu. Nothing is written until
  /// the editor is closed with a change; a new expression opens holding the
  /// number showing, its keys kept under it.
  void _altExpression(TransformGroup group, List<TransformAxis> cells,
      BridgeTransform transform) {
    if (group.colour) return;
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.attached) return;
    final over = box.localToGlobal(Offset.zero) & box.size;
    void open(TransformAxis axis) {
      final prop = axis.prop;
      final held = read(transform, prop).baseCurve;
      final fresh = held is! BridgeScalar_Expression;
      showExpressionEditor(
        context: context,
        over: over,
        value: held is BridgeScalar_Expression
            ? held
            : BridgeScalar_Expression(
                sampledScalar(
                        held, timeOfFrame(widget.comp, _playhead.value))
                    .toString(),
                newExpressionLanguage(context)),
        fresh: fresh,
        held: held,
        comp: widget.comp,
        layer: widget.layer,
        row: _expressionRow(prop),
        decimals: axis.decimals,
        // A new one is not previewed: a cancel would write it back.
        onLive: fresh
            ? null
            : (draft) => _liveExpression(_along(group, prop), draft),
        onRemove: () => _unexpress(group, prop),
        onConvert: (draft) => _expressionToKeys(group, prop, draft),
        onCommit: (next) => _commitExpressions(_along(group, prop), next),
      );
    }

    if (cells.length == 1 || group.isLinked) {
      open(cells.firstWhere(
          (axis) => read(transform, axis.prop).baseCurve is BridgeScalar_Expression,
          orElse: () => cells.first));
      return;
    }
    showMenuAt<void>(
      context: context,
      position: over.topLeft,
      width: 110,
      rows: (close) => [
        for (final (i, axis) in cells.indexed)
          MenuRow(
            key: ValueKey<String>('alt-expression-$i'),
            onPressed: () {
              close(null);
              open(axis);
            },
            child: MenuLabel(axisName(i)),
          ),
      ],
    );
  }

  void _commitExpressions(List<BridgeTransformProp> props, BridgeScalar value) =>
      _writeExpressions(props, [for (final _ in props) value]);

  void _writeExpressions(List<BridgeTransformProp> props, List<BridgeScalar> values) {
    _throttle.cancel();
    _clearLive();
    _setTransforms(props: props, values: values);
    setState(() => _staged = null);
    widget.onChanged();
  }

}

({
  Map<BridgeTransformProp, BridgeScalar> values,
  BridgeOrient orient,
  bool curved,
  bool? aeOrder,
})? _copiedTransform;

double? placementDefault(BridgeClip? clip, BridgeTransformProp prop) {
  final content = clip?.placementTransform;
  if (content == null) return null;
  late final centre = pictureCentre(clip!.effects, Size(content.width, content.height));
  return switch (prop) {
    BridgeTransformProp.anchorX => centre.dx,
    BridgeTransformProp.anchorY => centre.dy,
    BridgeTransformProp.positionX => content.centre.$1,
    BridgeTransformProp.positionY => content.centre.$2,
    BridgeTransformProp.scaleX || BridgeTransformProp.scaleY => 100,
    BridgeTransformProp.rotation => 0,
    BridgeTransformProp.opacity => 100,
    _ => null,
  };
}

void resetPlacement(LayerReference layer, BridgeClip clip, VoidCallback changed) {
  final props = [for (final p in BridgeTransformProp.values)
    if (placementDefault(clip, p) != null) p];
  layer.setTransforms(clip: clip.id, props: props,
      values: [for (final p in props) BridgeScalar.static_(placementDefault(clip, p)!)]);
  changed();
}

/// The Transform heading's menu, in Effect controls and in the Timeline: a
/// keyframe on every transform property at the playhead, the Layer menu's own
/// Transform rows, and the whole transform as one thing to copy to other
/// layers. A heading outside the selection is about its own layer.
void showTransformMenu(BuildContext context, Offset at, LayerReference layer,
    {required VoidCallback onChanged, ClipArtworkBinding? artwork}) {
  final app = Provider.of<LumitState>(context, listen: false);
  final ui = Provider.of<LumitUiState>(context, listen: false);
  final lasting = lastingContext(context);
  final presets = [
    MenuEntry(l10n.savePresetEllipsis, () => saveBuiltInTransform(lasting,layer)),
    MenuEntry(l10n.loadPresetEllipsis, () async {
      final path=await pickPresetToOpen();
      if(path==null)return;
      try {
        final text=await readEffectPreset(path:path);
        final frame=ui.playheadFrame.value;
        if(artwork!=null){
          artwork.placement.edit((target) => target.pasteEffects(text:text,atFrame:artwork.placement.sourceFrame(frame)));
        }else{
          layer.pasteEffects(text:text,atFrame:frame);
        }
        onChanged();
      } catch (error) {
        app.postNotice(l10n.presetFileNotPreset,error:true, cause: error);
      }
    }),
  ];
  if (layer.graphClip!=null||artwork!=null) {
    showMenuEntriesAt(context,at,presets);
    return;
  }
  if (!ui.selectedLayerIds.contains(layer.internallayerId)) {
    ui.setSelection([layer]);
  }
  final entry = ui.model.byId(layer.internallayerId);
  if (entry == null) return;
  final id = layer.internallayerId.toString();
  List<TransformGroup> groupsOf(BridgeLayerEntry e) => [
        for (final group in transformGroups(
          threeD: e.info.switches.threeD,
          modes: e.info.axisModes,
          kind: e.info.kind,
          twoNode: e.info.camera?.twoNode ?? false,
          light: e.info.light,
          material: e.info.material,
          ownColour: e.info.transform.ownColour != null,
        ))
          if (group.section == TransformSection.transform) group,
      ];
  final groups = groupsOf(entry);
  final locked = entry.info.switches.locked;
  final channels = currentGraphChannels(
      ui, [for (final group in groups) transformGroupPath(id, group)]);
  final copied = _copiedTransform;
  showMenuEntriesAt(context, at, [
    MenuEntry(
        l10n.tipAddKeyframe,
        channels.isEmpty || locked
            ? null
            : () {
                if (toggleKeysAtPlayhead(app, ui, channels)) onChanged();
              },
        action: 'keyframe.toggle'),
    MenuEntry.divider(),
    ...transformRows(app, ui),
    MenuEntry.divider(),
    ...presets,
    MenuEntry.divider(),
    MenuEntry(l10n.menuCopy, () {
      _copiedTransform = (
        values: {
          for (final group in groups)
            for (final axis in group.axes)
              axis.prop: read(entry.info.transform, axis.prop),
        },
        orient: entry.info.transform.orient,
        curved: entry.info.transform.curvedPath,
        aeOrder: entry.info.switches.threeD
            ? entry.info.transform.depth?.afterEffectsOrder
            : null,
      );
    }),
    MenuEntry(
        l10n.menuPaste,
        copied == null
            ? null
            : onSelection(app, ui, (target) {
                final info = target.info;
                if (info.switches.locked) {
                  app.postNotice(l10n.layerIsLocked);
                  return;
                }
                final props = [
                  for (final group in groupsOf(target))
                    for (final axis in group.axes)
                      if (copied.values.containsKey(axis.prop)) axis.prop,
                ];
                final order = copied.aeOrder;
                if (order != null &&
                    info.switches.threeD &&
                    order != info.transform.depth?.afterEffectsOrder) {
                  const turns = [
                    BridgeTransformProp.rotationX,
                    BridgeTransformProp.rotationY,
                    BridgeTransformProp.rotation,
                  ];
                  target.layer.setTransforms(
                      props: turns,
                      values: [for (final _ in turns) _noChannel]);
                  target.layer.setAfterEffectsOrder(on_: order);
                }
                if (copied.orient != info.transform.orient &&
                    orientChoices(threeD: info.switches.threeD, kind: info.kind)
                        .contains(copied.orient)) {
                  target.layer.setOrient(orient: copied.orient);
                }
                if (copied.curved != info.transform.curvedPath) {
                  target.layer.setCurvedPath(curved: copied.curved);
                }
                writeTransforms(target.layer, target.layer.getTransform(),
                  props: props,
                  values: [for (final p in props) copied.values[p]!],
                );
                onChanged();
              })),
  ]);
}

/// What a camera or light channel reads on a transform that carries none -
/// every layer but a camera or a light. A still zero rather than a throw: the
/// rows are built from the kind, so nothing asks unless there is something to
/// answer with.
const BridgeScalar _noChannel = BridgeScalar.static_(0);

bool _isOrientation(BridgeTransformProp prop) =>
    prop == BridgeTransformProp.orientationX ||
    prop == BridgeTransformProp.orientationY ||
    prop == BridgeTransformProp.orientationZ;

BridgeScalar read(BridgeTransform tf, BridgeTransformProp prop) =>
    switch (prop) {
      BridgeTransformProp.anchorX => tf.anchorX,
      BridgeTransformProp.anchorY => tf.anchorY,
      BridgeTransformProp.positionX => tf.positionX,
      BridgeTransformProp.positionY => tf.positionY,
      BridgeTransformProp.positionZ => tf.positionZ,
      BridgeTransformProp.scaleX => tf.scaleX,
      BridgeTransformProp.scaleY => tf.scaleY,
      BridgeTransformProp.rotation => tf.rotation,
      BridgeTransformProp.rotationX => tf.rotationX,
      BridgeTransformProp.rotationY => tf.rotationY,
      BridgeTransformProp.opacity => tf.opacity,
      BridgeTransformProp.orientationX => tf.depth?.orientationX ?? _noChannel,
      BridgeTransformProp.orientationY => tf.depth?.orientationY ?? _noChannel,
      BridgeTransformProp.orientationZ => tf.depth?.orientationZ ?? _noChannel,
      BridgeTransformProp.anchorZ => tf.depth?.anchorZ ?? _noChannel,
      BridgeTransformProp.scaleZ =>
        tf.depth?.scaleZ ?? const BridgeScalar.static_(100),
      BridgeTransformProp.poiX =>
        tf.camera?.poiX ?? tf.light?.poiX ?? _noChannel,
      BridgeTransformProp.poiY =>
        tf.camera?.poiY ?? tf.light?.poiY ?? _noChannel,
      BridgeTransformProp.poiZ =>
        tf.camera?.poiZ ?? tf.light?.poiZ ?? _noChannel,
      BridgeTransformProp.zoom => tf.camera?.zoom ?? _noChannel,
      BridgeTransformProp.focusDistance =>
        tf.camera?.focusDistance ?? _noChannel,
      BridgeTransformProp.aperture => tf.camera?.aperture ?? _noChannel,
      BridgeTransformProp.blurLevel => tf.camera?.blurLevel ?? _noChannel,
      BridgeTransformProp.lightIntensity => tf.light?.intensity ?? _noChannel,
      BridgeTransformProp.lightColourR => tf.light?.colourR ?? _noChannel,
      BridgeTransformProp.lightColourG => tf.light?.colourG ?? _noChannel,
      BridgeTransformProp.lightColourB => tf.light?.colourB ?? _noChannel,
      BridgeTransformProp.coneAngle => tf.light?.coneAngle ?? _noChannel,
      BridgeTransformProp.coneFeather => tf.light?.coneFeather ?? _noChannel,
      BridgeTransformProp.lightRadius => tf.light?.radius ?? _noChannel,
      BridgeTransformProp.falloffDistance =>
        tf.light?.falloffDistance ?? _noChannel,
      BridgeTransformProp.lightWidth => tf.light?.width ?? _noChannel,
      BridgeTransformProp.lightHeight => tf.light?.height ?? _noChannel,
      BridgeTransformProp.shadowDarkness =>
        tf.light?.shadowDarkness ?? _noChannel,
      BridgeTransformProp.shadowDiffusion =>
        tf.light?.shadowDiffusion ?? _noChannel,
      BridgeTransformProp.hazeAmount => tf.light?.hazeAmount ?? _noChannel,
      BridgeTransformProp.hazeDensity => tf.light?.hazeDensity ?? _noChannel,
      BridgeTransformProp.hazeColourR => tf.light?.hazeColourR ?? _noChannel,
      BridgeTransformProp.hazeColourG => tf.light?.hazeColourG ?? _noChannel,
      BridgeTransformProp.hazeColourB => tf.light?.hazeColourB ?? _noChannel,
      BridgeTransformProp.hazeFalloff => tf.light?.hazeFalloff ?? _noChannel,
      BridgeTransformProp.hazeScatter => tf.light?.hazeScatter ?? _noChannel,
      BridgeTransformProp.hazeNoise => tf.light?.hazeNoise ?? _noChannel,
      BridgeTransformProp.hazeNoiseSize =>
        tf.light?.hazeNoiseSize ?? _noChannel,
      BridgeTransformProp.hazeNoiseSpeed =>
        tf.light?.hazeNoiseSpeed ?? _noChannel,
      BridgeTransformProp.backgroundBlur =>
        tf.light?.backgroundBlur ?? _noChannel,
      BridgeTransformProp.ambient => tf.material?.ambient ?? _noChannel,
      BridgeTransformProp.diffuse => tf.material?.diffuse ?? _noChannel,
      BridgeTransformProp.specular => tf.material?.specular ?? _noChannel,
      BridgeTransformProp.shininess => tf.material?.shininess ?? _noChannel,
      BridgeTransformProp.metal => tf.material?.metal ?? _noChannel,
      BridgeTransformProp.lightTransmission =>
        tf.material?.lightTransmission ?? _noChannel,
      BridgeTransformProp.reflection => tf.material?.reflection ?? _noChannel,
      BridgeTransformProp.grazing => tf.material?.grazing ?? _noChannel,
      BridgeTransformProp.grazingColourR =>
        tf.material?.grazingColourR ?? _noChannel,
      BridgeTransformProp.grazingColourG =>
        tf.material?.grazingColourG ?? _noChannel,
      BridgeTransformProp.grazingColourB =>
        tf.material?.grazingColourB ?? _noChannel,
      BridgeTransformProp.ownColourR => tf.ownColour?.r ?? _noChannel,
      BridgeTransformProp.ownColourG => tf.ownColour?.g ?? _noChannel,
      BridgeTransformProp.ownColourB => tf.ownColour?.b ?? _noChannel,
    };

/// [values] written to [props] of [layer], unless its transform [tf] holds them
/// already: a command that would move nothing makes no undo step.
void writeTransforms(LayerReference layer, BridgeTransform tf,
    {required List<BridgeTransformProp> props,
    required List<BridgeScalar> values}) {
  bool same(BridgeScalar a, BridgeScalar b) =>
      a is BridgeScalar_Static && b is BridgeScalar_Static
          ? (a.field0 - b.field0).abs() < 1e-4
          : a == b;
  for (var i = 0; i < props.length; i++) {
    if (!same(read(tf, props[i]), values[i])) {
      layer.setTransforms(props: props, values: values);
      return;
    }
  }
}

/// A copy of `tf` with one property replaced — what the preview renders.
///
/// Rebuilt field by field because the generated type has no `copyWith`: it is a
/// plain data class across the seam, which is the point of it.
BridgeTransform write(
        BridgeTransform tf, BridgeTransformProp prop, double value) =>
    writeScalar(tf, prop, BridgeScalar.static_(value));

BridgeTransform writeScalar(
    BridgeTransform tf, BridgeTransformProp prop, BridgeScalar replacement) {
  BridgeScalar pick(BridgeTransformProp p, BridgeScalar current) =>
      p == prop ? replacement : current;

  final camera = tf.camera;
  final light = tf.light;
  final material = tf.material;
  final depth = tf.depth;
  final own = tf.ownColour;
  return BridgeTransform(
    orient: tf.orient,
    curvedPath: tf.curvedPath,
    anchorX: pick(BridgeTransformProp.anchorX, tf.anchorX),
    anchorY: pick(BridgeTransformProp.anchorY, tf.anchorY),
    positionX: pick(BridgeTransformProp.positionX, tf.positionX),
    positionY: pick(BridgeTransformProp.positionY, tf.positionY),
    positionZ: pick(BridgeTransformProp.positionZ, tf.positionZ),
    scaleX: pick(BridgeTransformProp.scaleX, tf.scaleX),
    scaleY: pick(BridgeTransformProp.scaleY, tf.scaleY),
    rotation: pick(BridgeTransformProp.rotation, tf.rotation),
    rotationX: pick(BridgeTransformProp.rotationX, tf.rotationX),
    rotationY: pick(BridgeTransformProp.rotationY, tf.rotationY),
    opacity: pick(BridgeTransformProp.opacity, tf.opacity),
    // A layer that is not a camera has no channels to replace one in, and a
    // camera prop never reaches it: the rows come from the kind.
    camera: camera == null
        ? null
        : BridgeCameraChannels(
            poiX: pick(BridgeTransformProp.poiX, camera.poiX),
            poiY: pick(BridgeTransformProp.poiY, camera.poiY),
            poiZ: pick(BridgeTransformProp.poiZ, camera.poiZ),
            zoom: pick(BridgeTransformProp.zoom, camera.zoom),
            focusDistance:
                pick(BridgeTransformProp.focusDistance, camera.focusDistance),
            aperture: pick(BridgeTransformProp.aperture, camera.aperture),
            blurLevel: pick(BridgeTransformProp.blurLevel, camera.blurLevel),
          ),
    light: light == null
        ? null
        : BridgeLightChannels(
            poiX: pick(BridgeTransformProp.poiX, light.poiX),
            poiY: pick(BridgeTransformProp.poiY, light.poiY),
            poiZ: pick(BridgeTransformProp.poiZ, light.poiZ),
            intensity: pick(BridgeTransformProp.lightIntensity, light.intensity),
            colourR: pick(BridgeTransformProp.lightColourR, light.colourR),
            colourG: pick(BridgeTransformProp.lightColourG, light.colourG),
            colourB: pick(BridgeTransformProp.lightColourB, light.colourB),
            coneAngle: pick(BridgeTransformProp.coneAngle, light.coneAngle),
            coneFeather:
                pick(BridgeTransformProp.coneFeather, light.coneFeather),
            radius: pick(BridgeTransformProp.lightRadius, light.radius),
            falloffDistance:
                pick(BridgeTransformProp.falloffDistance, light.falloffDistance),
            width: pick(BridgeTransformProp.lightWidth, light.width),
            height: pick(BridgeTransformProp.lightHeight, light.height),
            shadowDarkness:
                pick(BridgeTransformProp.shadowDarkness, light.shadowDarkness),
            shadowDiffusion:
                pick(BridgeTransformProp.shadowDiffusion, light.shadowDiffusion),
            hazeAmount: pick(BridgeTransformProp.hazeAmount, light.hazeAmount),
            hazeDensity:
                pick(BridgeTransformProp.hazeDensity, light.hazeDensity),
            hazeColourR:
                pick(BridgeTransformProp.hazeColourR, light.hazeColourR),
            hazeColourG:
                pick(BridgeTransformProp.hazeColourG, light.hazeColourG),
            hazeColourB:
                pick(BridgeTransformProp.hazeColourB, light.hazeColourB),
            hazeFalloff:
                pick(BridgeTransformProp.hazeFalloff, light.hazeFalloff),
            hazeScatter:
                pick(BridgeTransformProp.hazeScatter, light.hazeScatter),
            hazeNoise: pick(BridgeTransformProp.hazeNoise, light.hazeNoise),
            hazeNoiseSize:
                pick(BridgeTransformProp.hazeNoiseSize, light.hazeNoiseSize),
            hazeNoiseSpeed:
                pick(BridgeTransformProp.hazeNoiseSpeed, light.hazeNoiseSpeed),
            backgroundBlur:
                pick(BridgeTransformProp.backgroundBlur, light.backgroundBlur),
          ),
    ownColour: own == null
        ? null
        : BridgeOwnColour(
            r: pick(BridgeTransformProp.ownColourR, own.r),
            g: pick(BridgeTransformProp.ownColourG, own.g),
            b: pick(BridgeTransformProp.ownColourB, own.b),
          ),
    material: material == null
        ? null
        : BridgeMaterialChannels(
            ambient: pick(BridgeTransformProp.ambient, material.ambient),
            diffuse: pick(BridgeTransformProp.diffuse, material.diffuse),
            specular: pick(BridgeTransformProp.specular, material.specular),
            shininess: pick(BridgeTransformProp.shininess, material.shininess),
            metal: pick(BridgeTransformProp.metal, material.metal),
            lightTransmission: pick(BridgeTransformProp.lightTransmission,
                material.lightTransmission),
            reflection: pick(BridgeTransformProp.reflection, material.reflection),
            grazing: pick(BridgeTransformProp.grazing, material.grazing),
            grazingColourR: pick(
                BridgeTransformProp.grazingColourR, material.grazingColourR),
            grazingColourG: pick(
                BridgeTransformProp.grazingColourG, material.grazingColourG),
            grazingColourB: pick(
                BridgeTransformProp.grazingColourB, material.grazingColourB),
          ),
    depth: depth == null
        ? null
        : BridgeDepthChannels(
            orientationX:
                pick(BridgeTransformProp.orientationX, depth.orientationX),
            orientationY:
                pick(BridgeTransformProp.orientationY, depth.orientationY),
            orientationZ:
                pick(BridgeTransformProp.orientationZ, depth.orientationZ),
            anchorZ: pick(BridgeTransformProp.anchorZ, depth.anchorZ),
            scaleZ: pick(BridgeTransformProp.scaleZ, depth.scaleZ),
            afterEffectsOrder: depth.afterEffectsOrder,
          ),
  );
}

