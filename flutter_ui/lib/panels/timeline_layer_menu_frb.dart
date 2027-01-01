// The layer menu: the one right-click menu a layer has wherever it is shown,
// in the Timeline's outline, on its bar, in the Hierarchy and over the
// picture. Built from the menu bar's own rows, so a row here runs the same
// code as the Layer and Edit menus and wears the same chord.

import '../panels/paste_attributes.dart';
import 'dart:math' as math;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/panels/timeline_capabilities.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/streams.dart';
import 'package:lumit_flutter/src/rust/api/template.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/engine_labels.dart' show deleteStepName;
import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart';
import '../shell/menu_layer_frb.dart';
import '../shell/create_captions_dialog_frb.dart' show createCaptionsFrb;
import '../shell/precompose_dialog_frb.dart' show showPrecomposeDialogFrb;
import '../shell/stretch_dialog_frb.dart';
import 'layer_source_menu.dart';
import 'template_place.dart' show decomposeInPlace;
import 'preset_actions.dart' show saveTextStylePreset;
import 'text_animation_presets.dart' show textPresetRows;
import '../state/beats_notice.dart' show detectCompBeats;
import '../state/dock.dart';
import '../widgets/controls.dart';
import '../widgets/layer_picker.dart';
import 'audio_streams_menu_frb.dart';
import 'control_rows.dart' show layerControlRow;
import 'cut_kinds.dart' show transitionMenu;
import 'layer_fold_frb.dart' show asOneUndoStep, hasFlow;
import 'retime_commands.dart';
import 'sequence_view_frb.dart';
import 'stagger_panel_frb.dart' show showStaggerPanel;
import 'timeline_extras_frb.dart' show showLabelPicker;
import 'timeline_group_row_frb.dart'
    show groupSelectedLayers, ungroupSelection, moveTimelineEntries,
        moveToGroupEntries;
import 'timeline_razor.dart' show splitSelectionAtPlayhead;
import 'transform_rows_frb.dart' show hasThreeDSwitch;
import 'package:lumit_flutter/state/group_clock.dart';
import 'track_point_menu.dart' show followEntries;

/// Front the Project panel with [item] picked in it. Picking a layer fronts
/// Effect controls, so the pick alone would land behind that tab.
void revealInProject(LumitUiState ui, ItemReference item) {
  setPanelVisible(ui.split, Panel.project, true);
  activatePanelTab(ui.split, Panel.project);
  ui.activePane.value = Panel.project.pane();
  ui.panelsChanged();
  ui.projectPickRequest.value = item;
}

Future<void> showMenuEntriesAt(
  BuildContext context,
  Offset position,
  List<MenuEntry> items, {
  double width = 250,
}) =>
    showLumitPopup<void>(
      context: context,
      position: position,
      builder: (close) =>
          menuEntryList(items, () => close(null), width: width),
    );

/// The layer menu at [position], for [layer]. A layer outside the selection is
/// selected first, so the menu is about the row that was clicked and every
/// row then acts on the whole selection. [onRename] starts the inline rename
/// where the caller has one; without it the row stays out. [view] is what the
/// panel the layer is shown in does with its own rows.
Future<void> showLayerMenuFrb(
  BuildContext context, {
  required LayerReference layer,
  required Offset position,
  VoidCallback? onRename,
  List<MenuEntry> view = const [],
}) {
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  if (ui.selectedComp == null) return Future.value();
  final id = layer.internallayerId;
  if (!ui.selectedLayerIds.contains(id)) ui.setSelection([layer]);
  final entry = ui.model.layers
      .where((e) => e.layer.internallayerId == id)
      .firstOrNull;
  if (entry == null) return Future.value();
  return showMenuEntriesAt(
    context,
    position,
    layerMenuEntries(lastingContext(context), app, ui, entry,
        onRename: onRename, view: view, at: position),
  );
}

/// Every row of the layer menu for [entry], the one that was clicked, with the
/// rest of the selection behind it. Own commands first, then the clipboard,
/// then arranging and appearance, with Delete last. A row that could never
/// apply to this layer is left out; one that could with another selection is
/// greyed.
List<MenuEntry> _compositionMoves(
  LumitUiState ui,
  List<BridgeLayerEntry> entries,
) {
  const movable = {
    BridgeLayerKind.footage,
    BridgeLayerKind.solid,
    BridgeLayerKind.precomp,
    BridgeLayerKind.text,
    BridgeLayerKind.shape,
    BridgeLayerKind.sequence,
    BridgeLayerKind.nullLayer,
    BridgeLayerKind.audio,
  };
  if (entries.isEmpty || entries.any((e) => !movable.contains(e.info.kind))) {
    return const [];
  }
  final ids = [for (final entry in entries) entry.layer.internallayerId];
  final locked = entries.any((e) => e.info.switches.locked);
  final destinations = [
    for (final entry in ui.model.heldCutLayers)
      if (entry.info.kind != BridgeLayerKind.audio &&
          !ids.contains(entry.layer.internallayerId))
        for (final clip in entry.info.clips)
          if (clip.sourceIsComp && clip.artworkLabel == null && clip.angle == null &&
              ui.frameOn(entry.layer) >= clip.startFrame &&
              ui.frameOn(entry.layer) < clip.endFrame)
            MenuEntry(
              clip.sourceName == entry.info.name
                  ? clip.sourceName
                  : '${clip.sourceName} · ${entry.info.name}',
              locked || entry.info.switches.locked
                  ? null
                  : () => ui.transferTimelineSelection(
                      layers: ids, into: clip.id, linked: ui.linkedForEdit),
            ),
  ];
  return [
    if (ui.hasTimelineParent)
      MenuEntry(l10n.cutMoveToParent, locked ? null : () =>
          ui.transferTimelineSelection(layers: ids, linked: ui.linkedForEdit)),
    if (destinations.isNotEmpty)
      MenuEntry.submenu(l10n.cutMoveIntoComposition, destinations),
  ];
}

List<MenuEntry> layerMenuEntries(
  BuildContext context,
  LumitState app,
  LumitUiState ui,
  BridgeLayerEntry entry, {
  VoidCallback? onRename,
  List<MenuEntry> view = const [],
  Offset? at,
}) {
  final comp = ui.selectedComp!;
  final layer = entry.layer;
  final containingGroup = ui.model.groups
      .where((group) => group.members.contains(layer.internallayerId))
      .lastOrNull;
  final info = entry.info;
  final kind = info.kind;
  final entries = selectedEntries(ui);
  final many = entries.length > 1;
  final locked = info.switches.locked;
  final unlocked = [
    for (final e in entries)
      if (!e.info.switches.locked) e,
  ];
  final leaving = [
    for (final e in unlocked)
      if (containingGroup?.members.contains(e.layer.internallayerId) ?? false)
        e.layer.internallayerId,
  ];

  // A locked layer holds its place and its contents: the rows that would
  // change it grey out, and copying stays, since copying is not editing.
  VoidCallback? editing(VoidCallback? run) =>
      unlocked.isEmpty ? null : run;

  final creates = _createRows(app, ui, entry);
  final source = _sourceItem(layer);

  return [
    if (source case final ItemReference_Composition precomp)
      MenuEntry(l10n.projectOpen, () => ui.openNestedComp(layer, precomp.field0)),
    if (!many && (kind == BridgeLayerKind.precomp ||
        (info.clips.length == 1 && info.clips.single.sourceIsComp &&
            info.clips.single.angle == null && info.clips.single.artworkLabel == null)))
      MenuEntry(l10n.decomposeInPlace, locked ? null : () =>
          decomposeInPlace(app, ui, comp, layer)),
    if (onRename != null)
      MenuEntry(l10n.rename, many || locked ? null : onRename,
          action: 'layer.rename'),
    MenuEntry(l10n.menuLayerSettings,
        () => layerSettingsOf(context, app, ui, layer),
        action: 'layer.settings'),
    MenuEntry.divider(),
    if (view.isNotEmpty) ...[...view, MenuEntry.divider()],
    MenuEntry.submenu(l10n.menuEffect,
        effectMenuEntries(app, ui, [for (final e in unlocked) e.layer])),
    if (_styled(kind))
      MenuEntry.submenu(l10n.menuLayerStyles, styleRows(app, ui)),
    if (_sounds(kind))
      MenuEntry.submenu(
          l10n.menuAudio,
          audioRows(app, ui, entry,
              createCaptions: (l) => unawaited(createCaptionsFrb(context, l)))),
    if (canRetime(entry) || info.clips.any(canRetimeClip))
      MenuEntry(l10n.tipSpeedGraph, speedGraphRow(context, ui, on: entry),
          action: 'layer.retime.speed'),
    if (!info.ownsClipLane)
      MenuEntry.submenu(l10n.retime, [
        if (canRetime(entry)) MenuEntry(
            info.retime == null
                ? l10n.menuEnableRetime
                : l10n.menuDisableRetime,
            editing(() => setRetime(context,
                unlocked.where(canRetime).toList(), info.retime == null)),
            action: 'layer.retime.enable'),
        if (canRetime(entry))
          MenuEntry(
              l10n.menuClipSpeed,
              editing(() => askForSpeed(
                  context, unlocked.where(canRetime).toList(), const []))),
        MenuEntry(l10n.menuStretch,
            editing(() => _stretch(context, app, ui, entry, unlocked))),
        if (canRetime(entry))
          MenuEntry(
              l10n.cutFreezeFrame,
              switch ([
                for (final e in unlocked)
                  if (canRetime(e) && canFreezeAt(e, ui.frameOn(e.layer))) e,
              ]) {
                [] => null,
                final held => () => askToFreeze(
                    context, held, const [], at ?? _menuOrigin(context)),
              }),
        MenuEntry(l10n.easingReverse, reverseRow(context, ui)),
      ])
    else if (soleClips([entry]).firstOrNull?.clip case final own?)
      MenuEntry.submenu(
          l10n.retime,
          _clipRetimeRows(context, ui, own, soleClips(unlocked),
              at ?? _menuOrigin(context))),
    MenuEntry.submenu(l10n.menuMarkers, markerRows(app, ui)),
    if (!many && (info.captionRow || kind == BridgeLayerKind.text))
      MenuEntry(info.captionRow ? l10n.presetSaveCaption : l10n.presetBrowserText,
          () => saveTextStylePreset(context, ui, layer)),
    if (kind == BridgeLayerKind.text)
      MenuEntry.submenu(l10n.menuAnimateText, textPresetRows(app, ui)),
    if (canReplaceSource(entry))
      ReplaceSourceEntry(() => replaceSourceRows(context, app, ui)),
    if (creates.isNotEmpty) MenuEntry.submenu(l10n.menuCreate, creates),
    // Not inside a node graph, whose rows the engine cannot name.
    if (ui.templateControls.offers(comp))
      MenuEntry.submenu(l10n.controlsAdd, _controlRows(ui, entry, entries)),
    if (info.ownsClipLane && info.clips.isNotEmpty) ...[
      MenuEntry(l10n.copySequenceShape, () {
        try {
          sequenceShapeClipboard = layer.copySequenceShape();
        } catch (_) {}
      }),
      MenuEntry(
          l10n.pasteSequenceShape,
          sequenceShapeClipboard == null
              ? null
              : editing(() {
                  final shape = sequenceShapeClipboard!;
                  asOneUndoStep(app.project, () {
                    for (final e in unlocked) {
                      if (!e.info.ownsClipLane || e.info.clips.isEmpty) continue;
                      try {
                        e.layer.pasteSequenceShape(text: shape);
                      } catch (_) {}
                    }
                  });
                  app.notifyDocumentChanged();
                })),
    ],
    MenuEntry.divider(),
    MenuEntry(l10n.menuCut, editing(() => cutSelectionFrb(app, ui)),
        action: 'edit.cut'),
    MenuEntry(l10n.menuCopy, () => copySelectionFrb(ui),
        action: 'edit.copy'),
    MenuEntry(l10n.menuPaste, () => pasteSelectionFrb(app, ui, comp, layer),
        action: 'edit.paste'),
    MenuEntry(l10n.cutPasteAttributes,
        ui.clipboard.attributes == null ? null : () => pasteAttributes(context, ui),
        action: 'cut.paste.attributes'),
    if (ui.clipboard.lastAttributes != null)
      MenuEntry(l10n.pasteLastAttributes,
          ui.clipboard.attributes == null ? null : () => pasteAttributes(context, ui, repeat: true),
          action: 'cut.paste.lastAttributes'),
    MenuEntry(
        l10n.menuDuplicate,
        () => duplicateLayersFrb(app, ui, [for (final e in entries) e.layer]),
        action: 'layer.duplicate'),
    MenuEntry(l10n.menuSplitLayer, editing(() {
      if (splitSelectionAtPlayhead(ui, app.project)) {
        app.notifyDocumentChanged();
      }
    }), action: 'layer.split'),
    MenuEntry(
        l10n.menuTrimToWorkArea,
        comp.getWorkArea() == null
            ? null
            : editing(() => _trimToWorkArea(app, ui, comp, unlocked))),
    MenuEntry.divider(),
    MenuEntry.submenu(l10n.menuTransform, transformRows(app, ui)),
    MenuEntry.submenu(l10n.menuArrange, arrangeRows(app, ui)),
    MenuEntry.submenu(l10n.columnParent, _parentRows(app, ui, entry, unlocked)),
    MenuEntry.submenu(l10n.menuBlendingMode, blendRows(app, ui)),
    MenuEntry.submenu(l10n.menuTrackMatte, matteRows(app, ui)),
    MenuEntry(l10n.menuLabelColour, () async {
      final picked = await showLabelPicker(
          context, at ?? _menuOrigin(context),
          keyPrefix: 'tl-label');
      if (picked == null) return;
      // A label is one of the writes a locked layer still takes.
      asOneUndoStep(app.project, () {
        for (final e in entries) {
          try {
            if (e.layer.getLabel() != picked) e.layer.setLabel(label: picked);
          } catch (_) {}
        }
      });
      app.notifyDocumentChanged();
    }),
    MenuEntry.divider(),
    MenuEntry.submenu(l10n.columnSwitches, [
      _switchRow(app, ui, comp, entry, entries, l10n.switchHidden,
          BridgeLayerSwitch.visible, !info.switches.visible,
          inverted: true, action: 'layer.toggle.visible'),
      lockRow(app, ui),
      MenuEntry.divider(),
      _switchRow(app, ui, comp, entry, entries, l10n.switchSolo,
          BridgeLayerSwitch.solo, info.switches.solo),
      _switchRow(app, ui, comp, entry, entries, l10n.switchShy,
          BridgeLayerSwitch.shy, info.switches.shy),
      _switchRow(app, ui, comp, entry, entries, l10n.switchGuide,
          BridgeLayerSwitch.guide, info.switches.guide),
      MenuEntry.divider(),
      if (hasThreeDSwitch(kind)) threeDRow(app, ui),
      _switchRow(app, ui, comp, entry, entries, l10n.switchAcceptsLights,
          BridgeLayerSwitch.acceptsLights, info.switches.acceptsLights),
      if (hasFlow(info)) flowRow(app, ui),
    ]),
    MenuEntry.submenu(l10n.menuSelectSimilar, [
      MenuEntry(
          l10n.menuSelectSameKind,
          () => ui.setSelection([
                for (final e in ui.model.layers)
                  if (e.info.kind == kind) e.layer,
              ])),
      MenuEntry(
          l10n.menuSelectSameLabel,
          () => ui.setSelection([
                for (final e in ui.model.layers)
                  if (e.info.label == info.label) e.layer,
              ])),
    ]),
    MenuEntry.divider(),
    if (ui.model.groups.isNotEmpty)
      MenuEntry.submenu(l10n.moveToGroup, moveToGroupEntries(context, comp,
          [for (final entry in unlocked) entry.layer.internallayerId])),
    if (containingGroup != null)
      MenuEntry(l10n.moveOutOfGroup, leaving.isEmpty ? null : () =>
        moveTimelineEntries(
            context, comp, leaving, leaving.first, BridgeGroupDrop.outside)),
    if (ui.model.groups.any((g) => g.members.any(ui.selectedLayerIds.contains)))
      MenuEntry(l10n.menuUngroup, () {
        if (ungroupSelection(comp: comp, layerIds: ui.selectedLayerIds)) {
          app.notifyDocumentChanged();
        }
      }, action: 'layer.ungroup')
    else
      MenuEntry(l10n.menuGroupLayers, () {
        if (groupSelectedLayers(
          comp: comp,
          layerIds: [for (final e in entries) e.layer.internallayerId],
          name: l10n.groupDefaultName,
        )) {
          app.notifyDocumentChanged();
        }
      }, action: 'layer.group'),
    MenuEntry(
        l10n.menuPreCompose,
        editing(() => showPrecomposeDialogFrb(
              context: context,
              comp: comp,
              selectedLayers: [for (final e in unlocked) e.layer],
              ui: ui,
              workspace: ui.workspace,
            )),
        action: 'layer.precompose'),
    ..._compositionMoves(ui, entries),
    if (many) MenuEntry(l10n.menuStaggerLayers, () => showStaggerPanel(ui)),
    if (many) transitionMenu(app, comp, entries),
    if (source != null)
      MenuEntry(l10n.menuRevealInProject, () => revealInProject(ui, source)),
    MenuEntry.divider(),
    MenuEntry(
        l10n.delete,
        editing(() {
          asOneUndoStep(app.project, () {
            for (final e in unlocked) {
              try {
                e.layer.delete();
              } catch (_) {}
            }
          }, name: deleteStepName([for (final e in unlocked) e.info.name]));
          ui.clearSelection();
          app.notifyDocumentChanged();
        }),
        action: 'edit.delete.selection'),
  ];
}

List<MenuEntry> _clipRetimeRows(BuildContext context, LumitUiState ui,
        BridgeClip own, List<RetimeClip> clips, Offset at) =>
    [
      MenuEntry(
          own.retimed ? l10n.menuDisableRetime : l10n.menuEnableRetime,
          clips.isEmpty
              ? null
              : () => toggleClipRetime(context, clips, !own.retimed),
          action: 'layer.retime.enable'),
      MenuEntry(l10n.menuClipSpeed,
          clips.isEmpty ? null : () => askForSpeed(context, const [], clips)),
      MenuEntry(l10n.menuStretch,
          clips.isEmpty ? null : () => askToStretchClips(context, clips)),
      MenuEntry(
          l10n.cutFreezeFrame,
          clips.any((c) => frameUnder(ui, c) != null)
              ? () => askToFreeze(context, const [], clips, at)
              : null),
      MenuEntry(l10n.easingReverse,
          clips.isEmpty ? null : () => reverseClips(context, clips)),
    ];

/// Add to controls ▸: the layer's own rows a control of the composition's
/// graphics template can name. One that is a control is ticked, and choosing
/// it removes the control. Every selected layer that has the row goes with
/// the one clicked, as one undo step.
List<MenuEntry> _controlRows(LumitUiState ui, BridgeLayerEntry entry,
    List<BridgeLayerEntry> entries) {
  final controls = ui.templateControls;
  bool pictured(BridgeLayerInfo info) => switch (info.kind) {
        BridgeLayerKind.footage || BridgeLayerKind.precomp => true,
        BridgeLayerKind.sequence =>
          info.source is ItemReference_Footage ||
              info.source is ItemReference_Composition,
        _ => false,
      };
  MenuEntry row(
      String label, BridgeRowKind kind, bool Function(BridgeLayerInfo) has) {
    BridgeRowRef of(BridgeLayerEntry e) =>
        layerControlRow(kind, e.layer.internallayerId, label);
    final on = controls.controlFor(of(entry)) != null;
    return MenuEntry(
      label,
      () {
        final rows = [
          of(entry),
          for (final e in entries)
            if (e.layer.internallayerId != entry.layer.internallayerId &&
                has(e.info))
              of(e),
        ];
        on ? controls.remove(rows) : controls.add(rows);
      },
      checked: on,
    );
  }

  final kind = entry.info.kind;
  return [
    if (kind == BridgeLayerKind.text)
      row(l10n.controlsWords, BridgeRowKind.text,
          (i) => i.kind == BridgeLayerKind.text),
    if (pictured(entry.info))
      row(l10n.controlsFootage, BridgeRowKind.source, pictured),
    row(l10n.controlsVisibility, BridgeRowKind.visible, (_) => true),
  ];
}

bool _sounds(BridgeLayerKind kind) =>
    kind == BridgeLayerKind.footage ||
    kind == BridgeLayerKind.sequence ||
    kind == BridgeLayerKind.precomp ||
    kind == BridgeLayerKind.audio;

bool _styled(BridgeLayerKind kind) =>
    kind == BridgeLayerKind.footage ||
    kind == BridgeLayerKind.solid ||
    kind == BridgeLayerKind.precomp ||
    kind == BridgeLayerKind.text ||
    kind == BridgeLayerKind.shape ||
    kind == BridgeLayerKind.sequence;

/// Where the menu was opened, for a picker that follows it: the pointer has
/// not moved, so the menu's own anchor is the right place.
Offset _menuOrigin(BuildContext context) {
  final box = context.findRenderObject();
  return box is RenderBox ? box.localToGlobal(Offset.zero) : Offset.zero;
}

/// The project item a layer draws, or null for a layer that is its own
/// source, such as a solid made here, a text or a camera.
ItemReference? _sourceItem(LayerReference layer) {
  try {
    return layer.getSourceItem();
  } catch (_) {
    return null;
  }
}

/// A switch for the whole selection, written as one call and one undo step,
/// every layer taking the clicked row's new state. [inverted] rows name the
/// off state, as Hidden does.
MenuEntry _switchRow(
  LumitState app,
  LumitUiState ui,
  CompositionReference comp,
  BridgeLayerEntry entry,
  List<BridgeLayerEntry> entries,
  String label,
  BridgeLayerSwitch which,
  bool on, {
  bool inverted = false,
  String? action,
}) =>
    MenuEntry(
      label,
      () {
        try {
          comp.setSwitchOnLayers(
            clicked: entry.layer.internallayerId,
            layers: [for (final e in entries) e.layer.internallayerId],
            switch_: which,
            on_: inverted ? on : !on,
          );
          app.notifyDocumentChanged();
        } catch (_) {}
      },
      action: action,
      checked: on,
    );

List<MenuEntry> audioRows(
    LumitState app, LumitUiState ui, BridgeLayerEntry entry,
    {void Function(LayerReference layer)? createCaptions}) {
  final layer = entry.layer;
  final locked = entry.info.switches.locked;
  final entries = selectedEntries(ui);
  final comp = ui.selectedComp;
  BridgeAudioStreams? streams;
  if (!locked) {
    try {
      streams = layer.audioStreams();
    } catch (_) {}
  }
  final several = streams?.several ?? false;
  // The ticks are the layer's own choice, kept here so a press shows at once.
  final chosen = {...?streams?.chosen};
  return [
    if (comp != null) ...[
      _switchRow(app, ui, comp, entry, entries, l10n.audioMute,
          BridgeLayerSwitch.audible, !entry.info.switches.audible,
          inverted: true),
      MenuEntry.divider(),
    ],
    if (entry.info.carriesPictureSound)
      MenuEntry(
        l10n.menuDetachAudio,
        locked
            ? null
            : () async {
                var refused = false;
                final project = app.project?..beginUndoGroup();
                for (final e in entries) {
                  if (e.info.switches.locked || !e.info.carriesPictureSound) {
                    continue;
                  }
                  try {
                    await e.layer.detachAudio();
                  } catch (_) {
                    refused = true;
                  }
                }
                project?.endUndoGroup();
                if (refused) app.postNotice(l10n.detachAudioNoSound);
                app.notifyDocumentChanged();
              },
      ),
    MenuEntry(
      l10n.menuKeepPitch,
      locked
          ? null
          : () {
              final follows = !entry.info.pitchFollowsSpeed;
              asOneUndoStep(app.project, () {
                for (final e in entries) {
                  if (e.info.switches.locked) continue;
                  try {
                    e.layer.setPitchFollowsSpeed(follows: follows);
                  } catch (_) {}
                }
              });
              app.notifyDocumentChanged();
            },
      checked: !entry.info.pitchFollowsSpeed,
    ),
    if (comp != null)
      MenuEntry(l10n.menuDetectBeats,
          () => detectCompBeats(app, comp, layer: entry.layer)),
    if (streams != null && streams.streams.length > 1) ...[
      MenuEntry.divider(),
      for (final stream in streams.streams)
        MenuEntry.toggle(
          audioStreamLabel(stream),
          () {
            // A layer plays at least one stream. Silence is the mute's job.
            if (chosen.contains(stream.place) && chosen.length == 1) return;
            if (!chosen.remove(stream.place)) chosen.add(stream.place);
            setPickedAudioStreams(
              app.project,
              [
                for (final e in entries)
                  if (!e.info.switches.locked)
                    (
                      streams: () => e.layer.audioStreams(),
                      set: (List<int> places) =>
                          e.layer.setAudioStreams(streams: places),
                    ),
              ],
              chosen.toList()..sort(),
            );
            app.notifyDocumentChanged();
          },
          checked: () => chosen.contains(stream.place),
        ),
    ],
    if (several) ...[
      MenuEntry.divider(),
      MenuEntry(l10n.menuSplitAudioStreams,
          locked ? null : () => layerAudioStreams(app, entries, split: true)),
      MenuEntry(l10n.menuMergeAudioStreams,
          locked ? null : () => layerAudioStreams(app, entries, split: false)),
    ],
    if (createCaptions != null) ...[
      MenuEntry.divider(),
      MenuEntry(l10n.menuCreateCaptions, () => createCaptions(layer)),
    ],
  ];
}

/// Split or merge the selection's audio streams, one line in the status line
/// for the whole batch where nothing changed.
void layerAudioStreams(LumitState app, List<BridgeLayerEntry> entries,
    {required bool split}) {
  var changed = false;
  asOneUndoStep(app.project, () {
    for (final e in entries) {
      if (e.info.switches.locked) continue;
      try {
        changed |=
            split ? e.layer.splitAudioStreams() : e.layer.mergeAudioStreams();
      } catch (_) {}
    }
  });
  if (changed) {
    app.notifyDocumentChanged();
  } else {
    app.postNotice(split
        ? l10n.audioStreamsNothingToSplit
        : l10n.audioStreamsNothingToMerge);
  }
}

/// Create ▸: what this layer has something to make of. The new layers land
/// above the original, as a duplicate does.
List<MenuEntry> _createRows(
    LumitState app, LumitUiState ui, BridgeLayerEntry entry) {
  final kind = entry.info.kind;
  final locked = entry.info.switches.locked;
  final typed = kind == BridgeLayerKind.text;
  var vector = false;
  if (kind == BridgeLayerKind.footage && !locked) {
    try {
      vector = entry.layer.isVectorLayer();
    } catch (_) {}
  }
  Future<void> shapes(Set<BridgeLayerKind> kinds, {bool apart = false}) async {
    final frame = ui.playheadFrame.value;
    final picked = [
      for (final e in selectedEntries(ui))
        if (!e.info.switches.locked && kinds.contains(e.info.kind)) e,
    ];
    final project = picked.length > 1 ? app.project : null;
    project?.beginUndoGroup();
    for (final e in picked) {
      try {
        await e.layer.createShapes(frame: frame, apart: apart);
      } catch (_) {}
    }
    project?.endUndoGroup();
    app.notifyDocumentChanged();
  }

  return [
    if (typed)
      MenuEntry(l10n.menuCreateShapesFromText,
          locked ? null : () => shapes({BridgeLayerKind.text})),
    if (vector)
      MenuEntry(l10n.menuCreateShapesFromVector,
          locked ? null : () => shapes({BridgeLayerKind.footage})),
    if (typed || vector || kind == BridgeLayerKind.shape)
      MenuEntry(
          l10n.menuSplitIntoShapeLayers,
          locked
              ? null
              : () => shapes({
                    BridgeLayerKind.text,
                    BridgeLayerKind.footage,
                    BridgeLayerKind.shape,
                  }, apart: true)),
    if (typed)
      MenuEntry(
          l10n.menuCreatePointsFromText,
          locked
              ? null
              : () {
                  asOneUndoStep(app.project, () {
                    for (final e in selectedEntries(ui)) {
                      if (e.info.switches.locked ||
                          e.info.kind != BridgeLayerKind.text) {
                        continue;
                      }
                      try {
                        e.layer.createPointsFromText();
                      } catch (_) {}
                    }
                  });
                  app.notifyDocumentChanged();
                }),
  ];
}

List<MenuEntry> _parentRows(LumitState app, LumitUiState ui,
    BridgeLayerEntry entry, List<BridgeLayerEntry> unlocked) {
  final all = ui.model.layers;
  void set(UuidValue? parent) {
    final frame = ui.playheadFrame.value;
    asOneUndoStep(app.project, () {
      for (final e in unlocked) {
        // Its own parent can't be, and the one it has makes no undo step.
        if (e.layer.internallayerId == parent ||
            e.info.parent == parent && e.info.follows == null) {
          continue;
        }
        try {
          e.layer.setParent(parent: parent, frame: frame);
        } catch (_) {}
      }
    });
    app.notifyDocumentChanged();
  }

  return [
    MenuEntry(l10n.none, unlocked.isEmpty ? null : () => set(null),
        checked: entry.info.parent == null),
    MenuEntry.divider(),
    for (var i = 0; i < all.length; i++)
      if (all[i].layer.internallayerId != entry.layer.internallayerId)
        MenuEntry(
          numberedLayer(i + 1, all[i].info.name),
          unlocked.isEmpty ? null : () => set(all[i].layer.internallayerId),
          checked: entry.info.follows == null &&
              entry.info.parent == all[i].layer.internallayerId,
        ),
    ...followEntries(ui, entry, unlocked),
  ];
}

Future<void> _stretch(BuildContext context, LumitState app, LumitUiState ui,
    BridgeLayerEntry entry, List<BridgeLayerEntry> unlocked) async {
  final percent = await showStretchDialogFrb(
    context: context,
    durationFrames: entry.info.outFrame - entry.info.inFrame,
  );
  if (percent == null) return;
  asOneUndoStep(app.project, () {
    for (final e in unlocked) {
      try {
        e.layer.stretch(speedPercent: percent);
      } catch (_) {}
    }
  });
  app.notifyDocumentChanged();
}

/// Trim to work area: each picked layer's ends pulled in to the work area,
/// keeping where its content sits in time. A layer wholly outside it is left
/// alone, as there is nothing of it to keep.
void _trimToWorkArea(LumitState app, LumitUiState ui,
    CompositionReference comp, List<BridgeLayerEntry> unlocked) {
  final work = comp.getWorkArea();
  if (work == null) return;
  final start = comp.frameAtTime(time: work.inPoint);
  final end = comp.frameAtTime(time: work.outPoint);
  asOneUndoStep(app.project, () {
    for (final e in unlocked) {
      final span = e.info.span;
      if (clockOf(e.layer) case final clock?) {
        final (from, to) = ownSpan(e, ui.model.fps);
        final (low, high) = clock.ownWindow(start.toDouble(), end.toDouble());
        final on = ClockedComp(comp, clock, e.layer);
        if (math.min(high, to) <= math.max(low, from)) continue;
        if (low <= from && high >= to) continue;
        try {
          e.layer.setSpan(
            span: BridgeSpan(
              inPoint: low > from ? on.timeOfOwn(low) : span.inPoint,
              outPoint: high < to ? on.timeOfOwn(high) : span.outPoint,
              startOffset: span.startOffset,
            ),
          );
        } catch (_) {}
        continue;
      }
      final newIn = e.info.inFrame < start ? start : e.info.inFrame;
      final newOut = e.info.outFrame > end ? end : e.info.outFrame;
      if (newOut <= newIn) continue;
      if (newIn == e.info.inFrame && newOut == e.info.outFrame) continue;
      try {
        e.layer.setSpan(
          span: BridgeSpan(
            inPoint: comp.timeOfFrame(frame: newIn),
            outPoint: comp.timeOfFrame(frame: newOut),
            startOffset: span.startOffset,
          ),
        );
      } catch (_) {}
    }
  });
  app.notifyDocumentChanged();
}
