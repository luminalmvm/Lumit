import 'asset_preview_frame.dart';
import 'cut_kinds.dart';
import 'caption_layers.dart' show isCaptionLayer;
import 'dart:io';
import 'preset_library.dart';
import 'preset_actions.dart';
import 'dart:async';
import '../shell/dialog_frame.dart';
import 'preset_preview_engine.dart';
import 'viewer_stage.dart' show TransparencyGridPainter;
import 'package:flutter/gestures.dart'
    show DragStartBehavior, PointerDeviceKind, PointerScrollEvent, kPrimaryButton;
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:flutter/rendering.dart' show ScrollCacheExtent;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/presets.dart';
import 'package:lumit_flutter/src/rust/api/presets/models.dart';
import 'package:lumit_flutter/src/rust/api/shell.dart' show revealInFolder;
import 'package:lumit_flutter/src/rust/api/template/library.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/settings_account.dart' show askBefore;
import '../shell/theme_name_dialog.dart';
import '../shell/template_save_dialog.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/project_item.dart';
import '../state/dock.dart' show Panel, PanelPane;
import '../theme/theme.dart';
import '../state/drag_payloads.dart';
import '../state/effect_target.dart';
import '../state/external_links.dart' show effectManualUrl, openExternalLink;
import '../state/file_dialogs.dart';
import '../state/template_library.dart';
import '../widgets/colour_picker.dart' show PickedColour;
import '../widgets/controls.dart';
import '../widgets/name_direction.dart';
import '../widgets/edge_fade.dart';
import '../widgets/twirl_sweep.dart';
import 'effect_param_row_frb.dart'
    show byEffectLabel, effectHeading, effectMatches, effectSchema;
import 'expressions_panel_frb.dart' show panelBar;
import 'graph_groups.dart' show savedGroupsChanged;
import 'preset_save.dart';
import 'template_place.dart';
import 'timeline_extras_frb.dart' show DoubleTap, Segment, SegmentOption, showMenuAt;
import '../state/tools.dart' show ToolGroup, ToolMode;

part 'effects_presets_templates.dart';
part 'presets_browser.dart';
part 'preset_selection.dart';
part 'model_stand_view.dart';
part 'preset_previews.dart';
part 'text_style_picker.dart';

class EffectsPresetsPanelFrb extends StatefulWidget {
  /// The preset file seams, injected by tests so no plugin channel opens.
  final Future<String?> Function()? savePicker;
  final Future<String?> Function()? loadPicker;

  /// The library listing seam, injected by tests so no real library is read.
  final List<BridgePresetInfo> Function()? presetsLister;

  final List<String> Function()? groupsLister;

  /// The catalogue seam, on the same footing as [presetsLister]. It exists so a
  /// test can put a *discovered plugin* in the list without a real bundle
  /// installed on the machine running it — the engine's own scan is tested
  /// where it lives (`crates/lumit-ofx/tests/discover.rs`), and what this panel
  /// owes is the grouping, the fold and the provenance tag.
  final List<BridgeEffectInfo> Function()? effectsLister;

  final bool library;
  const EffectsPresetsPanelFrb({
    this.library=false,
    super.key,
    this.savePicker,
    this.loadPicker,
    this.presetsLister,
    this.groupsLister,
    this.effectsLister,
  });

  @override
  State<EffectsPresetsPanelFrb> createState() => _EffectsPresetsPanelFrbState();
}

class PresetsPanelFrb extends EffectsPresetsPanelFrb {
  const PresetsPanelFrb({super.key,super.presetsLister,super.groupsLister,super.savePicker,super.loadPicker}):super(library:true);
}

class _EffectsPresetsPanelFrbState extends State<EffectsPresetsPanelFrb> {
  List<BridgeLibraryTemplate> _templates = const [];

  String? _pickedTile;

  LumitUiState? _keysUi;
  bool Function()? _priorDelete;
  late final KeyEventCallback _tileKeys = _onTileKey;
  late final bool Function() _tileDelete = _deleteClaim;

  final List<List<LibraryPreset>> _tileGrids = [];
  final Map<int, int> _gridColumns = {};

  final _selected = <String>{};
  String? _anchor, _tapKey;
  DoubleTap _tap = DoubleTap();

  final TextEditingController _search = TextEditingController();

  /// The search field's focus, owned here so `Ctrl+F` can put the cursor in it
  /// (docs/07 §15, "Panels").
  final FocusNode _searchFocus = FocusNode();

  /// The shell state this panel is listening to, so the listener comes off the
  /// same object it went on.
  LumitUiState? _boundUi;

  /// The saved-preset library, read once and after each save — not per
  /// rebuild, which would scan a folder on every search keystroke.
  PresetLibrary? _library;
  PresetKind? _kind;
  int _scope=0;
  int _readId=0;
  bool _modelsListed=false;
  bool _tiles=true;
  late final PresetPreviews _previews;
  bool _compare=false;
  double _previewSize = 148;

  void _renameItem(LumitUiState ui, LibraryPreset item) {
    if (item.builtIn) return;
    if (item.template case final t?) {
      _renameTemplate(ui, t);
    } else if (item.file case final fx? when item.kind != PresetKind.nodes) {
      if (isOwnPreset(fx)) renamePreset(context, ui, fx);
    } else {
      _renameOther(ui,item);
    }
  }
  bool _preview=true;
  late List<BridgeEffectInfo> _catalogue;
  bool get _inLibrary => widget.library;

  List<String> _groups = const [];


  /// The headings the user has folded shut, by engine category name. Nothing
  /// here goes to the engine: which groups are open is how this panel is being
  /// looked at, not part of the document (the Project panel's `_closedFolders`
  /// keeps its folders the same way).
  final Set<String> _shut = <String>{};

  /// The saved-preset group's name in [_shut]. No engine category is called
  /// this, so one set holds the presets and the categories without collision.
  static const String _presetsKey = '*saved-presets';

  /// A group's name in [_shut] is its path after this.
  static const String _groupKey = '*group:';

  static const double _indent = 18;

  static const String _favouritesKey = '*favourites';

  /// The star by the search box is on: only the favourites are listed. How
  /// the panel is being looked at, like the folds, so it is not saved.
  bool _favouritesOnly = false;

  /// A saved preset's key in the workspace's favourites. An effect is starred
  /// under its own match name, which no preset can collide with because a
  /// preset's carries this prefix.
  static String _presetFavouriteKey(String name) => 'preset:$name';

  /// Whether a heading's rows are showing. A live search opens every group
  /// that still has a match in it, without disturbing what was folded — so
  /// clearing the field puts the folds back as they were.
  bool _isOpen(String key, String needle) =>
      needle.isNotEmpty || !_shut.contains(key);

  void _toggle(String key) =>
      setState(() => _shut.contains(key) ? _shut.remove(key) : _shut.add(key));

  @override
  void initState() {
    super.initState();
    _search.addListener(() => setState(() {}));
    _boundUi = Provider.of<LumitUiState>(context, listen: false);
    _boundUi!.panelSearchRequest.addListener(_onSearchRequested);
    _boundUi!.extensions.addListener(_extensionsChanged);
    if(_inLibrary){
      _boundUi!.presetsChanged.addListener(_refreshPresets);
      _boundUi!.presetCategoryRequest.addListener(_openCategory);
      if (_boundUi!.presetCategoryRequest.value != null) {
        WidgetsBinding.instance.addPostFrameCallback((_) => _openCategory());
      }
      savedGroupsChanged.addListener(_refreshPresets);
      _boundUi!.workspace.addListener(_redraw);
      _bindTileKeys(_boundUi!);
      _previews=PresetPreviews(_boundUi!);
      final settings=_boundUi!.workspace.presetBrowser;
      _compare=settings['compare']==true;
      _previewSize = (settings['width'] as num?)?.toDouble().clamp(96.0, 320.0) ??
          [106.0, 148.0, 196.0][(settings['size'] as int? ?? 1).clamp(0, 2)];
      _tiles=_boundUi!.workspace.presetBrowser['tiles']!=false;
      _preview=_boundUi!.workspace.presetBrowser['preview']!=false;
      _refreshPresets();
    }else{

      _catalogue=widget.effectsLister?.call()??effectSchema.effects;
    }
  }

  void _openCategory() {
    if (!mounted) return;
    final request = _boundUi!.presetCategoryRequest;
    final kind = PresetKind.values.asNameMap()[request.value];
    if (kind == null) return;
    request.value = null;
    _search.clear();
    _clearTiles();
    setState(() {
      _kind = kind;
      _scope = 0;
      _shut.remove(_presetsKey);
      _shut.remove('stock:${kind.name}');
    });
  }

  void _redraw(){if(mounted)setState((){});}
  void _extensionsChanged() {
    refreshTransitions();
    if (_inLibrary) { _refreshPresets(); return; }
    if (mounted) setState(() {_catalogue=widget.effectsLister?.call()??effectSchema.effects;});
  }

  void _onSearchRequested() {
    if (!mounted) return;
    if (_boundUi?.searchRequestIsFor(_inLibrary?Panel.presets:Panel.effectsAndPresets) ?? false) {
      _searchFocus.requestFocus();
    }
  }

  Future<void> _refreshPresets() async {
    final id=++_readId;
    final lister=widget.presetsLister;
    try{
      final PresetLibrary library;
      if(lister!=null){
        final effects=lister();
        library=PresetLibrary(BridgePresetIndex(effects:effects,groups:widget.groupsLister?.call()??const [],nodes:const [],graphs:const [],templates:const []),
          effects.map((fx)=>LibraryPreset.effect(fx)).toList());
      }else{
        library=await PresetLibrary.read(_boundUi!,refresh:true);
        if(!mounted||id!=_readId)return;
      }
      if(!mounted||id!=_readId)return;
      setState((){
        _library=library;
        _groups=library.index.groups.where((g){
          final held=library.disk.where((p)=>p.group==g||p.group.startsWith('$g/'));
          return held.isEmpty||held.any((p)=>!p.builtIn);
        }).toList();
        _readTemplates(library.index.templates);
      });
      if(lister!=null)return;
      final listed=_modelsListed;
      _modelsListed=true;
      await PresetLibrary.listModels(_boundUi!.workspace,again:!listed);
      if(mounted)setState((){});
    }catch(error){
      if(mounted)Provider.of<LumitState>(context,listen:false).postNotice(l10n.presetBrowserFailed, cause: error);
    }
  }

  @override
  void dispose() {
    _boundUi?.panelSearchRequest.removeListener(_onSearchRequested);
    _boundUi?.presetsChanged.removeListener(_refreshPresets);
    _boundUi?.presetCategoryRequest.removeListener(_openCategory);
    savedGroupsChanged.removeListener(_refreshPresets);
    _boundUi?.extensions.removeListener(_extensionsChanged);
    _search.dispose();
    _searchFocus.dispose();
    _boundUi?.workspace.removeListener(_redraw);
    if(_inLibrary){_previews.dispose();_disposeTemplates();}
    super.dispose();
  }

  static const _trackWords = ['motion', 'planar', 'pin', 'tracking', 'tracker'];

  bool _isTrackTool(ToolMode tool, String needle) =>
      tool.label.toLowerCase().contains(needle) ||
      needle.length > 2 &&
          _trackWords
              .skip(tool == ToolMode.trackPoint ? 3 : 0)
              .any((word) => word.startsWith(needle));

  Widget _trackTool(LumitTheme t, LumitUiState ui, ToolMode tool) => HoverMark(
        builder: (context, lit) => GestureDetector(
          key: ValueKey(tool == ToolMode.trackPoint
              ? 'fx-tool-track-point'
              : 'fx-tool-track-surface'),
          behavior: HitTestBehavior.opaque,
          onTap: () => ui.tools.select(tool),
          child: Container(
            height: 20,
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: Row(
              children: [
                lumitIcon(tool.icon,
                    size: iconSize, color: t.textSecondary),
                const SizedBox(width: 6),
                Text(tool.label,
                    style: t.body.copyWith(
                        color:
                            Color.lerp(t.textSecondary, t.textPrimary, lit))),
              ],
            ),
          ),
        ),
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ui = Provider.of<LumitUiState>(context);
    final needle = _search.text.trim().toLowerCase();
    if(_inLibrary)return _browser(t,ui,needle);
    final audio = ui.workspace.audioWorkspace;
    final ofx = {for(final kind in transitionKinds) if(kind.group==3) kind.matchName};
    final transitions = [
      if(!audio) for(final kind in transitionKinds)
        for(final item in PresetLibrary.transitionItems(kind))
          if(needle.isEmpty || item.name.toLowerCase().contains(needle) || l10n.presetBrowserTransitions.toLowerCase().contains(needle)) item,
    ];
    final catalogue = [
      for (final effect in _catalogue)
        if ((!audio || effect.category == 'audio') && !ofx.contains(effect.name)) effect,
    ];

    // Grouped in schema order, so the headings come out in the order the engine
    // declares. Under a heading the effects are sorted by name below.
    final grouped = <String, List<BridgeEffectInfo>>{};
    final headings = <String, String>{};
    for (final effect in catalogue) {
      // A discovered plugin arrives with its own declared grouping as its
      // category (docs/12 §2.6), so it groups and folds through exactly this
      // map — no second list, no plugin branch. A plugin that declared no
      // grouping at all has nothing to head it with, and this is the only place
      // that knows the word for that — audio plugins deliberately declare none
      // (neither standard has OFX's menu path), so the one Audio plugins group
      // sits beside the OFX ones (AP5).
      final heading = effectHeading(effect);
      // A named heading always wins, as it does in the Add-effect menu: the
      // Audio group holds Lumit's own effects and the installed plugins
      // together, the built-ins bring the engine's Audio heading and the
      // plugins bring none, and heading the lot "Audio plugins" because a
      // plugin was read last would misname every built-in under it.
      if (effect.categoryLabel.isNotEmpty) {
        headings[effect.category] = heading;
      } else {
        headings.putIfAbsent(effect.category, () => heading);
      }
      if (needle.isNotEmpty && !effectMatches(effect, heading, needle)) {
        continue;
      }
      grouped.putIfAbsent(effect.category, () => []).add(effect);
    }
    for (final effects in grouped.values) {
      effects.sort(byEffectLabel);
    }
    _categories = [if (transitions.isNotEmpty) 'transitions', ...grouped.keys];
    final anyFavourite = catalogue.any((e) => ui.workspace.isFavouriteEffect(e.name));
    if(!anyFavourite)_favouritesOnly=false;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          height: 26,
          color: t.surface1,
          padding: const EdgeInsets.symmetric(horizontal: 6),
          child: panelBar(
            least: 140,
            child: Row(
            children: [
              LumitTooltip(
                message: l10n.tipFavouritesOnly,
                child: HouseButton(
                  key: const ValueKey('fx-favourites-only'),
                  frameless: true,
                  small: true,
                  padding: const EdgeInsets.all(1),
                  onPressed: anyFavourite
                      ? () => setState(() => _favouritesOnly = !_favouritesOnly)
                      : null,
                  child: lumitToggle(LumitIcon.star,
                      on: _favouritesOnly,
                      size: iconSize,
                      color: !anyFavourite
                          ? t.textDisabled
                          : _favouritesOnly
                              ? t.textPrimary
                              : t.textMuted),
                ),
              ),
              const SizedBox(width: 4),
              Expanded(
                child: HouseTextField(
                  key: const ValueKey('fx-search'),
                  controller: _search,
                  focusNode: _searchFocus,
                  hint: l10n.search,
                  width: 160,
                ),
              ),
            ],
          ),
          ),
        ),
        Expanded(
          child: Builder(builder: (context) {
            final favouriteRows=_favouriteRows(t,ui,grouped,needle);
            final tools=[
              if(!audio&&needle.isNotEmpty)
                for(final tool in ToolMode.builtMembersOf(ToolGroup.track))
                  if(_isTrackTool(tool,needle)) tool,
            ];
            if(_favouritesOnly?favouriteRows.isEmpty:grouped.isEmpty && transitions.isEmpty && tools.isEmpty){
              return Center(child: Text(l10n.noEffectsMatch, style: t.small));
            }
            return GestureDetector(
              behavior: HitTestBehavior.opaque,
              onSecondaryTapDown: (d) => _groundMenu(d.globalPosition, ui),
              child: EdgeFade(
                axis: Axis.vertical,
                reach: 16,
                child: ListView(
                padding: const EdgeInsets.symmetric(vertical: 4),
                children: _favouritesOnly
                    ? favouriteRows
                    : [
                        for (final tool in tools) _trackTool(t, ui, tool),
                        ...favouriteRows,
                        if (transitions.isNotEmpty) ...[
                          _heading(t,group:'transitions',label:l10n.presetBrowserTransitions,open:_isOpen('transitions',needle)),
                          if (_isOpen('transitions',needle))
                            for(final item in transitions)
                              LiftDraggable<Object>(data: PresetDrag(item,_app,ui),
                                feedback: FloatSurface(child:Padding(padding:const EdgeInsets.all(6),child:Text(item.name,style:t.small))),
                                child: HoverMark(builder:(context,lit)=>GestureDetector(
                                  behavior: HitTestBehavior.opaque,
                                  onDoubleTap:()=>applyLibraryPreset(_app,ui,item),
                                  child:Container(color:t.m.inkAt(.08 * lit),
                                    padding: const EdgeInsetsDirectional.fromSTEB(24,3,6,3),
                                    child:Text(item.name,style:t.small,maxLines:1,overflow:TextOverflow.ellipsis))))),
                        ],
                        for (final entry in grouped.entries) ...[
                          _heading(
                            t,
                            group: entry.key,
                            label: headings[entry.key] ?? entry.key,
                            open: _isOpen(entry.key, needle),
                          ),
                          if (_isOpen(entry.key, needle))
                            for (final effect in entry.value)
                              _EffectRow(
                                key: ValueKey<String>('fx-item-${effect.name}'),
                                effect: effect,
                                onApply: () => _apply(ui, effect),
                                canApply: () => _canApply(ui, effect),
                                favourite:
                                    ui.workspace.isFavouriteEffect(effect.name),
                                onToggleFavourite: () => _star(ui, effect.name),
                                onCatalogueChanged: () => setState(() {}),
                              ),
                        ],
                      ],
              ),
              ),
            );
          }),
        ),
      ],
    );
  }

  bool _canApply(LumitUiState ui, [BridgeEffectInfo? effect]) =>
      selectedEffectTargets(ui, ui.selectedLayers.value).any((target) =>
          effect == null || effect.category == 'audio' || !target.audioOnly(ui));

  /// Onto the clip picked in the Cut timeline when there is one, else every
  /// selected layer. With nothing selected it does nothing.
  Future<void> _apply(LumitUiState ui, BridgeEffectInfo effect) =>
      _land(ui, EffectDragData(effect.name, effect.label, audio: effect.category == 'audio'));

  Future<void> _land(LumitUiState ui, EffectDragData data) async {
    final targets = selectedEffectTargets(ui, ui.selectedLayers.value)
        .where((target) => data.supportsAudio || !target.audioOnly(ui))
        .toList();
    if (targets.isEmpty) return;
    final app = Provider.of<LumitState>(context, listen: false);
    final project = targets.length > 1 ? app.project : null;
    project?.beginUndoGroup();
    try {
      for (final target in targets) {
        await data.landOn(target.layer,
            clip: target.clip, atFrame: ui.playheadFrame.value);
      }
    } finally {
      project?.endUndoGroup();
    }
    if (!mounted) return;
    app.notifyDocumentChanged();
    ui.model.refresh();
    setState(() {});
  }

  List<String> _categories = const [];

  void _expandAll() => setState(_shut.clear);

  void _collapseAll() => setState(() => _shut
    ..addAll(_categories)
    ..add(_favouritesKey)
    ..add(_presetsKey)
    ..addAll(_groups.map((g) => '$_groupKey$g'))
    ..addAll(PresetKind.values.map((kind)=>'stock:${kind.name}'))
    ..addAll(_templateGroups.map((g) => '$_groupKey$g')));

  List<Widget> _foldRows(void Function(void Function()) run) => [
        MenuRow(
          key: const ValueKey('fx-expand-all'),
          enabled: _shut.isNotEmpty,
          onPressed: () => run(_expandAll),
          child: MenuLabel(l10n.expandAll, enabled: _shut.isNotEmpty),
        ),
        MenuRow(
          key: const ValueKey('fx-collapse-all'),
          onPressed: () => run(_collapseAll),
          child: Text(l10n.collapseAll),
        ),
      ];

  void _groundMenu(Offset at, LumitUiState ui) {
    final layers = ui.selectedLayers.value;
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) {
        void run(void Function() act) {
          close(null);
          act();
        }

        return [
          if(_inLibrary)...[
          if(ui.selectedComp case final comp?)
            MenuRow(onPressed:()=>run(()=>saveGraphicsTemplate(context,comp)),
              child:Text(l10n.presetSaveComposition)),
          MenuRow(
            key: const ValueKey('fx-ground-new-group'),
            onPressed: () => run(() => _newGroup('')),
            child: Text(l10n.presetNewGroup),
          ),
          MenuRow(
            key: const ValueKey('fx-ground-save'),
            enabled: layers.isNotEmpty,
            onPressed: () => run(() => _save(layers)),
            child: MenuLabel(l10n.savePresetEllipsis, enabled: layers.isNotEmpty),
          ),
          MenuRow(
            key: const ValueKey('fx-ground-load'),
            enabled: layers.isNotEmpty,
            onPressed: () => run(() => _load(layers)),
            child: MenuLabel(l10n.loadPresetEllipsis, enabled: layers.isNotEmpty),
          ),
          const MenuDivider(),
          ],
          ..._foldRows(run),
        ];
      },
    );
  }

  /// The engine hands back the text; choosing where it goes is the picker's job
  /// and writing it is Dart's, so the engine never opens a file dialogue. The
  /// dialogue starts in the preset library folder, so a plain save lands where
  /// the listing will find it. Save takes the first selected layer, the primary.
  Future<void> _save(List<LayerReference> layers) async {
    final picker = widget.savePicker;
    await saveLayerPreset(context, _boundUi!, layers.first,
        picker: picker == null ? null : (_) => picker());
  }

  Future<void> _load(List<LayerReference> layers) async {
    final path=await (widget.loadPicker??pickPresetToOpen)();
    if(path==null||!mounted)return;
    await applyLibraryPreset(Provider.of<LumitState>(context,listen:false),_boundUi!,
      LibraryPreset.effect(BridgePresetInfo(name:File(path).uri.pathSegments.last.replaceFirst(RegExp(r'\.[^.]+$'),''),path:path,group:'',keyed:false)));
    _refreshPresets();
  }

  /// A heading and its twirl: the whole strip is the target, the way the
  /// Timeline's section headers are, and the triangle points right while the
  /// rows under it are away.
  ///
  /// A heading over saved presets names its group in [library], empty for the
  /// top of the library: it has the groups' menu, and a preset dropped on it
  /// moves into it.
  Widget _heading(
    LumitTheme t, {
    required String group,
    required String label,
    required bool open,
    int depth = 0,
    String? library,
    int? count,
    Widget? end,
  }) {
    final strip = HoverMark(
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>('fx-group-$group'),
          behavior: HitTestBehavior.opaque,
          onTap: () => _toggle(group),
          onSecondaryTapDown: (d) =>
              _groupMenu(d.globalPosition, group, open, library),
          child: Padding(
            padding: EdgeInsetsDirectional.fromSTEB(
                4 + depth * _indent, depth == 0 ? 6 : 2, 10, 2),
            child: Row(
              children: [
                TwirlSweep(
                  open: open,
                  onToggle: () => _toggle(group),
                  child: TwirlTurn(
                    open: open,
                    child: lumitIcon(
                      open ? LumitIcon.twirlOpen : LumitIcon.twirlClosed,
                      size: iconSize,
                      color: Color.lerp(t.textMuted, t.textPrimary, lit)!,
                    ),
                  ),
                ),
                const SizedBox(width: 2),
                if (library != null && library.isNotEmpty)
                  Padding(padding: const EdgeInsetsDirectional.only(end: 5),
                    child: glyph.LumitIcon(LumitIcons.folder, size: 14, colour: t.textMuted)),
                Expanded(
                  child: Text(label,
                      style: (_inLibrary ? t.body : t.small).copyWith(
                          color: Color.lerp(_inLibrary ? t.textSecondary : t.textMuted, t.textPrimary, lit)),
                      overflow: TextOverflow.ellipsis),
                ),
                if (end != null)
                  Padding(padding: const EdgeInsetsDirectional.only(end: 5), child: end),
                if (count != null) Text('$count',style: t.small.copyWith(color:t.textMuted)),
              ],
            ),
          ),
        ),
    );
    if (library == null) return strip;
    return DragTarget<Object>(
      onWillAcceptWithDetails:(d)=> switch(d.data){
        final List<LibraryPreset> items => items.isNotEmpty && items.every((p)=>!p.builtIn),
        final data => _dragItem(data)?.builtIn==false || _source(data)!=null,
      },
      onAcceptWithDetails:(d){
        final source = _source(d.data);
        if (source != null) {
          saveGraphicsTemplate(context, source, initialGroup: library);
        } else {
          final data=d.data;
          _moveItems(_boundUi!,data is List<LibraryPreset>?data:[_dragItem(data)!],library);
        }
      },
      builder: (context, candidate, _) => candidate.isEmpty
          ? strip
          : ColoredBox(color: t.m.drop.withValues(alpha: 0.1), child: strip),
    );
  }

  /// The menu on a heading: folding, for all of them, and for a heading over
  /// saved presets what [library] names, empty for the top of the library. The
  /// presets that come with Lumit aren't in the library, so their group can't be
  /// renamed or deleted.
  void _groupMenu(Offset at, String key, bool open, String? library) {
    final layers =
        Provider.of<LumitUiState>(context, listen: false).selectedLayers.value;
    final folder = library == null ? null : _libraryFolder(library);
    final own = folder != null && library!.isNotEmpty && folder.existsSync();
    final ui=_boundUi!;
    final contents=library==null?<LibraryPreset>[]:_items(ui).where((p){
      final group=p.folder(ui.workspace);
      return !p.builtIn&&(library.isEmpty||group==library||group.startsWith('$library/'));
    }).toList();
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) {
        void run(void Function() act) {
          close(null);
          act();
        }

        return [
          if (key.startsWith(_PresetBrowser._modelsKey))
            MenuRow(
              key: const ValueKey('preset-models-refresh-folder'),
              onPressed: () => run(_readModelsAgain),
              child: Text(l10n.assetsRefresh),
            ),
          if (_modelRoot(key) case final folder?) ...[
            MenuRow(
              key: const ValueKey('preset-models-reveal'),
              onPressed: () => run(() => revealInFolder(path: folder)),
              child: Text(l10n.projectShowInFolder),
            ),
            MenuRow(
              key: const ValueKey('preset-models-remove'),
              onPressed: () => run(() => _removeModels(folder)),
              child: Text(l10n.presetRemoveModels),
            ),
            const MenuDivider(),
          ],
          if (library != null) ...[
            if (library.isEmpty || own)
              MenuRow(
                key: const ValueKey('preset-group-new'),
                onPressed: () => run(() => _newGroup(library)),
                child: Text(l10n.presetNewGroup),
              ),
            if(contents.isNotEmpty)
              MenuRow(onPressed:()=>run(()=>_pack(ui,contents)),child:MenuLabel(l10n.presetBrowserPack)),
            if (library.isEmpty) ...[
              MenuRow(
                key: const ValueKey('preset-group-save'),
                enabled: layers.isNotEmpty,
                onPressed: () => run(() => _save(layers)),
                child: MenuLabel(l10n.savePresetEllipsis,
                    enabled: layers.isNotEmpty),
              ),
              MenuRow(
                key: const ValueKey('preset-group-load'),
                enabled: layers.isNotEmpty,
                onPressed: () => run(() => _load(layers)),
                child: MenuLabel(l10n.loadPresetEllipsis,
                    enabled: layers.isNotEmpty),
              ),
            ],
            if (own)
              MenuRow(
                key: const ValueKey('preset-group-rename'),
                onPressed: () => run(() => _renameGroup(library)),
                child: Text(l10n.renameEllipsis),
              ),
            if (folder != null && folder.existsSync())
              MenuRow(
                key: const ValueKey('preset-group-reveal'),
                onPressed: () =>
                    run(() => revealInFolder(path: folder.path)),
                child: Text(l10n.projectShowInFolder),
              ),
            const MenuDivider(),
          ],
          MenuRow(
            key: const ValueKey('fx-toggle'),
            onPressed: () => run(() => _toggle(key)),
            child: Text(open ? l10n.collapse : l10n.expand),
          ),
          ..._foldRows(run),
          if (own) ...[
            const MenuDivider(),
            MenuRow(
              key: const ValueKey('preset-group-delete'),
              onPressed: () => run(() => _deleteGroup(library)),
              child: Text(l10n.delete),
            ),
          ],
        ];
      },
    );
  }

  /// A group's folder in the user's library, which need not exist.
  Directory? _libraryFolder(String group) {
    final library = presetsDirPath();
    if (library == null) return null;
    return Directory(group.isEmpty
        ? library
        : '$library${Platform.pathSeparator}'
            '${group.replaceAll('/', Platform.pathSeparator)}');
  }

  void _presetMenu(Offset at, LumitUiState ui, BridgePresetInfo preset) {
    final own = isOwnPreset(preset);
    final canApply = canApplyPreset(ui,LibraryPreset.effect(preset));
    final favourite =
        ui.workspace.isFavouriteEffect(_presetFavouriteKey(preset.name));
    showMenuAt<void>(
      context: context,
      position: at,
      width: 220,
      rows: (close) {
        void run(void Function() act) {
          close(null);
          act();
        }

        return [
          MenuRow(
            key: const ValueKey('preset-apply'),
            enabled: canApply,
            onPressed: () => run(() => _applyPreset(ui, preset)),
            child: MenuLabel(l10n.effectAddToSelected,
                enabled: canApply),
          ),
          MenuRow(
            key: const ValueKey('preset-favourite'),
            onPressed: () =>
                run(() => _star(ui, _presetFavouriteKey(preset.name))),
            child: MenuLabel(l10n.tipFavourite, ticked: favourite),
          ),
          const MenuDivider(),
          if (own)
            MenuRow(onPressed:()=>run(()=>_pack(ui,[LibraryPreset.effect(preset)])),child:MenuLabel(l10n.presetBrowserPack)),
          if (own)
            MenuRow(
              key: const ValueKey('preset-rename'),
              onPressed: () => run(() => renamePreset(context, ui, preset)),
              child: MenuLabel(l10n.renameEllipsis),
            ),
          MenuRow(
            key: const ValueKey('preset-reveal'),
            onPressed: () => run(() => revealInFolder(path: preset.path)),
            child: MenuLabel(l10n.projectShowInFolder),
          ),
          if (own)
            _moveRow(ui,[LibraryPreset.effect(preset)],()=>close(null)),
          if (own) ...[
            const MenuDivider(),
            MenuRow(
              key: const ValueKey('preset-delete'),
              onPressed: () => run(() => _deleteItems(ui,[LibraryPreset.effect(preset)])),
              child: MenuLabel(l10n.delete),
            ),
          ],
        ];
      },
    );
  }

  Future<void> _newGroup(String parent) async {
    final name = await askThemeName(context,
        title: l10n.presetNewGroup, suggested: '', confirm: l10n.create);
    if (name == null || !mounted) return;
    _changeLibrary(
        () => makePresetGroup(group: parent.isEmpty ? name : '$parent/$name'),
        l10n.libraryNotMade(name));
    // Open where it went, so the new group shows.
    setState(() => _shut
      ..remove(_presetsKey)
      ..removeAll(_withParents(parent).map((g) => '$_groupKey$g')));
  }

  Future<void> _renameGroup(String group) async {
    final name = await askThemeName(context,
        title: l10n.rename,
        suggested: group.substring(group.lastIndexOf('/') + 1),
        confirm: l10n.rename);
    if (name == null) return;
    _changeLibrary(() {
      renamePresetGroup(group: group, name: name);
      _remapFolders(group,group.substring(0,group.lastIndexOf('/')+1)+name.trim());
    }, l10n.libraryNotRenamed(group.substring(group.lastIndexOf('/') + 1)));
  }

  Future<void> _deleteGroup(String group) async {
    final count = (_library?.disk??const <LibraryPreset>[]).where((p)=>!p.builtIn&&p.template==null&&!p.animatorFile)
        .where((p) => p.group == group || p.group.startsWith('$group/'))
        .length;
    if (count > 0 &&
        !await askBefore(
            context,
            l10n.presetDeleteGroup(
                group.substring(group.lastIndexOf('/') + 1), count),
            l10n.delete)) {
      return;
    }
    _changeLibrary(() {
      deletePresetGroup(group: group);
      _remapFolders(group,null);
    }, l10n.libraryNotDeleted(group.substring(group.lastIndexOf('/') + 1)));
  }

  void _remapFolders(String old,String? next){
    final ws=_boundUi!.workspace;
    for(final item in _items(_boundUi!)){
      if(item.path!=null&&item.template==null&&!item.animatorFile&&!ws.presetBrowser.containsKey('folder:${item.id}')) continue;
      final g=item.folder(ws);
      if(g==old||g.startsWith('$old/')){
        ws.putPreset(item.id,next==null?'':next+g.substring(old.length));
      }
    }
  }

  /// Change the library on disk, then read it again. A refusal, such as a
  /// name already taken, changes nothing and posts [refused].
  void _changeLibrary(void Function() change, String refused) {
    try {
      change();
    } catch (_) {
      _app.postNotice(refused, error: true);
    }
    savedGroupsChanged.value++;
  }

  /// Star something, or take the star off. The workspace saves itself; this
  /// only has to redraw, because the Favourites group above is built from the
  /// same set the star reads.
  void _star(LumitUiState ui, String key) {
    ui.workspace.toggleFavouriteEffect(key);
    setState(() {});
  }

  /// The Favourites heading and its rows: the starred effects in the order
  /// the list below has them, then the starred presets.
  ///
  /// It draws nothing at all until something is starred: a permanently empty
  /// heading at the top of the panel would be a standing instruction to use a
  /// feature, which is not what a heading is for. [grouped] is the already
  /// search-filtered effect list, so a search narrows Favourites exactly as it
  /// narrows everything under it.
  List<Widget> _favouriteRows(
    LumitTheme t,
    LumitUiState ui,
    Map<String, List<BridgeEffectInfo>> grouped,
    String needle,
  ) {
    final effects = [
      for (final entry in grouped.entries)
        for (final effect in entry.value)
          if (ui.workspace.isFavouriteEffect(effect.name)) effect,
    ];
    if(effects.isEmpty){      return const [];
    }
    // Narrowed to the favourites, the list is them: no heading, and nothing
    // a fold could hide.
    final open = _favouritesOnly || _isOpen(_favouritesKey, needle);
    return [
      if (!_favouritesOnly)
        _heading(t, group: _favouritesKey, label: l10n.favourites, open: open),
      if (open) ...[
        for (final effect in effects)
          _EffectRow(
            key: ValueKey<String>('fav-item-${effect.name}'),
            effect: effect,
            onApply: () => _apply(ui, effect),
            canApply: () => _canApply(ui, effect),
            favourite: true,
            onToggleFavourite: () => _star(ui, effect.name),
            onCatalogueChanged: () => setState(() {}),
          ),
      ],
    ];
  }

  static String _parentOf(String group) {
    final at = group.lastIndexOf('/');
    return at < 0 ? '' : group.substring(0, at);
  }

  static Iterable<String> _withParents(String group) sync* {
    for (var at = group; at.isNotEmpty; at = _parentOf(at)) {
      yield at;
    }
  }

  /// Apply a library preset's whole stack where [_apply] puts an effect. A
  /// file that has gone away just refreshes the listing.
  Future<void> _applyPreset(LumitUiState ui, BridgePresetInfo preset) async {
    await applyLibraryPreset(Provider.of<LumitState>(context,listen:false),ui,LibraryPreset.effect(preset));
  }
}

/// How wide the column the star sits in is — the same indent the rows already
/// had before their labels, so the star costs no width and the labels do not
/// move.
const double _starColumn = 22;

/// One row's star, and the tap that turns it on or off.
///
/// Filled with the accent when it is on. Off, it is drawn in the hairline and
/// only while [hovered]: an outlined star on every row was a column of noise
/// down the panel. The target is there either way.
Widget _star(BuildContext context,
    {required bool on,
    required bool hovered,
    required VoidCallback onToggle,
    required String name}) {
  final t = ThemeScope.of(context).theme;
  return LumitTooltip(
    message: on ? l10n.tipUnfavourite : l10n.tipFavourite,
    child: HoverMark(
      builder: (context, lit) => GestureDetector(
        key: ValueKey<String>(name),
        behavior: HitTestBehavior.opaque,
        onTap: onToggle,
        child: SizedBox(
          width: _starColumn,
          height: 20,
          child: on || hovered
              ? Center(
                  child: lumitToggle(
                    LumitIcon.star,
                    on: on,
                    size: iconSize,
                    color: on
                        ? t.textPrimary
                        : Color.lerp(t.hairlineStrong, t.textPrimary, lit)!,
                  ),
                )
              : null,
        ),
      ),
    ),
  );
}

Widget _libraryRow(
  BuildContext context, {
  required String label,
  required bool favourite,
  required VoidCallback onToggleFavourite,
  VoidCallback? onApply,
  required String starKey,
  bool picked = false,
  bool keyed = false,
  String? icon,
}) {
  final t = ThemeScope.of(context).theme;
  return HoverFill(
    inset: true,
    selected: picked,
    child: _Hovered(
      builder: (context, hovered) => SizedBox(
        height: 20,
        child: Row(
          children: [
            _star(context,
                on: favourite,
                hovered: hovered,
                onToggle: onToggleFavourite,
                name: starKey),
            if(icon!=null) Padding(padding:const EdgeInsetsDirectional.only(end:6),
              child:glyph.LumitIcon(icon,size:12,colour:t.textMuted)),
            Expanded(
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onDoubleTap: onApply,
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: Padding(
                    padding: const EdgeInsetsDirectional.only(end: 6),
                    child: Text(label,
                        style: t.body, overflow: TextOverflow.ellipsis),
                  ),
                ),
              ),
            ),
            if (keyed)
              Padding(
                padding: const EdgeInsetsDirectional.only(end: 8),
                child: LumitTooltip(
                  message: l10n.presetHasKeys,
                  child: glyph.LumitIcon(LumitIcons.selectedKey,
                      size: 10, colour: t.textMuted),
                ),
              ),
          ],
        ),
      ),
    ),
  );
}

class _Hovered extends StatefulWidget {
  final Widget Function(BuildContext context, bool hovered) builder;
  const _Hovered({required this.builder});

  @override
  State<_Hovered> createState() => _HoveredState();
}

class _HoveredState extends State<_Hovered> {
  bool _over = false;

  @override
  Widget build(BuildContext context) => MouseRegion(
        onEnter: (_) => setState(() => _over = true),
        onExit: (_) => setState(() => _over = false),
        child: widget.builder(context, _over),
      );
}

/// A saved preset's row: the same shape an effect's has, so the two halves of
/// the panel read as one list.
/// The `namespace` an entry carries when it came out of an OFX plugin — the
/// engine's own spelling (`NAMESPACE_OFX`).
const String _ofxNamespace = 'ofx';

/// And the one an audio plugin carries (`NAMESPACE_AUDIO`, AP5) — CLAP or
/// VST3, which the browser has no reason to tell apart.
const String _audioNamespace = 'audio';

class _EffectRow extends StatelessWidget {
  final BridgeEffectInfo effect;
  final VoidCallback onApply;

  /// Whether a layer or a clip is there to take it, asked as the menu opens.
  final bool Function() canApply;
  final bool favourite;
  final VoidCallback onToggleFavourite;

  final VoidCallback onCatalogueChanged;
  const _EffectRow({
    super.key,
    required this.effect,
    required this.onApply,
    required this.canApply,
    required this.favourite,
    required this.onToggleFavourite,
    required this.onCatalogueChanged,
  });

  /// The effect's own commands. What isn't Lumit's own says where it came from
  /// (docs/12 §2.6), in the context menu and nowhere else, so a plugin's row in
  /// the list is otherwise identical to a built-in's, and a plugin can be
  /// switched off there.
  void _menu(BuildContext context, Offset at) {
    final audio = effect.namespace == _audioNamespace;
    final plugin = effect.namespace == _ofxNamespace || audio;
    final applies = canApply();
    final manual = effectManualUrl(
      name: effect.name,
      category: effect.category,
      label: effect.label,
      namespace: effect.namespace,
    );
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) => FloatSurface(
        child: IntrinsicWidth(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              MenuRow(
                key: ValueKey<String>('fx-apply-${effect.name}'),
                enabled: applies,
                onPressed: () {
                  close(null);
                  onApply();
                },
                child: MenuLabel(l10n.effectAddToSelected,
                    enabled: applies),
              ),
              MenuRow(
                key: ValueKey<String>('fx-favourite-${effect.name}'),
                onPressed: () {
                  close(null);
                  onToggleFavourite();
                },
                child: MenuLabel(l10n.tipFavourite, ticked: favourite),
              ),
              if (manual case final page?)
                MenuRow(
                  key: ValueKey<String>('fx-manual-${effect.name}'),
                  onPressed: () {
                    close(null);
                    openExternalLink(page);
                  },
                  child: MenuLabel(l10n.effectManualPage),
                ),
              if (effect.namespace != 'builtin') ...[
                const MenuDivider(),
                Padding(
                  padding: const EdgeInsets.fromLTRB(10, 4, 10, 4),
                  child: Text(
                    audio
                        ? l10n.effectFromAudioPlugin
                        : plugin
                            ? l10n.effectFromPlugin
                            : l10n.effectFromExtension,
                    key: ValueKey<String>('fx-provenance-${effect.name}'),
                    style: ThemeScope.of(context)
                        .theme
                        .small
                        .copyWith(color: ThemeScope.of(context).theme.textMuted),
                  ),
                ),
              ],
              if (plugin)
                MenuRow(
                  key: ValueKey<String>('fx-disable-${effect.name}'),
                  onPressed: () {
                    close(null);
                    try {
                      setPluginEnabled(effect: effect.name, enabled: false);
                    } catch (_) {
                      // The preference file would not take it. The plugin is
                      // still off for this session, which is what was asked.
                    }
                    // An audio plugin plays from a baked mix, so the switch
                    // asks for a re-prepare — the switched-off list is part
                    // of the mix signature, and the rebake is what actually
                    // silences it (AP5).
                    final ui =
                        Provider.of<LumitUiState>(context, listen: false);
                    if (audio) ui.selectedComp?.audioPrepare();
                    effectSchema.forget();
                    ui.model.reread();
                    onCatalogueChanged();
                  },
                  child: MenuLabel(l10n.switchPluginOff),
                ),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final row = GestureDetector(
      behavior: HitTestBehavior.opaque,
      onSecondaryTapDown: (d) => _menu(context, d.globalPosition),
      child: _libraryRow(
        context,
        label: engineLabel(effect.label),
        favourite: favourite,
        onToggleFavourite: onToggleFavourite,
        onApply: onApply,
        starKey: 'fx-star-${effect.name}',
      ),
    );

    return LiftDraggable<EffectDragData>(
      data: EffectDragData(effect.name, engineLabel(effect.label),
          audio: effect.category == 'audio'),
      feedback: FloatSurface(
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
          child: Text(engineLabel(effect.label), style: t.small),
        ),
      ),
      child: row,
    );
  }
}
