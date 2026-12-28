import 'dart:async';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../main.dart' show LumitState, LumitUiState;
import '../shell/same_palette_dialog.dart';
import '../shell/settings_account.dart' show askBefore;
import '../shell/theme_name_dialog.dart';
import '../src/rust/api/palettes.dart';
import '../src/rust/api/project.dart';
import '../state/file_dialogs.dart' show droppedPaths;
import '../state/palettes.dart';
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/twirl_sweep.dart';
import 'fx_section.dart' show FxRenameField;
import 'grade_actions.dart' show shortClock;
import 'grade_controls.dart';
import 'palette_use.dart';
import 'timeline_extras_frb.dart' show Segment, SegmentOption;

class _SwatchDrag {
  final KeptPalette from;
  final int index;
  const _SwatchDrag(this.from, this.index);
}

const Size _chip = Size(28, 22);
const double _board = 40;

class PalettesPanelFrb extends StatefulWidget {
  const PalettesPanelFrb({super.key});

  @override
  State<PalettesPanelFrb> createState() => _PalettesPanelFrbState();
}

class _PalettesPanelFrbState extends State<PalettesPanelFrb> {
  late final LumitState _app = Provider.of<LumitState>(context, listen: false);
  late final LumitUiState _ui =
      Provider.of<LumitUiState>(context, listen: false);

  List<KeptPalette> _project = const [], _library = const [];
  late bool _inLibrary = _ui.workspace.paletteLibrary;
  late bool _using = _ui.workspace.paletteUse;
  late final Set<String> _hidden = _ui.workspace.hiddenPalettes;
  bool _taking = false, _dropping = false;
  int _reading = 0, _waiting = 0;
  Future<void> _saving = Future.value();
  final Map<String, String> _renamed = {};
  (String, int, PickedColour)? _live;
  (String, int)? _opening;
  String? _naming;
  final GlobalKey<ColourPickerTapState> _opened = GlobalKey();

  @override
  void initState() {
    super.initState();
    _project = palettesIn(_app.project);
    _app.addListener(_readProject);
    _ui.presetsChanged.addListener(_readLibrary);
    _readLibrary();
  }

  @override
  void dispose() {
    _app.removeListener(_readProject);
    _ui.presetsChanged.removeListener(_readLibrary);
    super.dispose();
  }

  List<KeptPalette> get _shown => _inLibrary ? _library : _project;

  void _readProject() {
    final now = palettesIn(_app.project);
    if (now.isEmpty && _project.isEmpty) return;
    setState(() => _project = now);
  }

  Future<void> _readLibrary() async {
    final id = ++_reading;
    final now = await palettesInLibrary();
    if (mounted && id == _reading && _waiting == 0) {
      setState(() => _library = now);
    }
  }

  bool _writeProject(List<BridgePalette> palettes) {
    final project = _app.project;
    if (project == null) return false;
    try {
      project.setProjectPalettes(palettes: palettes);
    } catch (_) {
      _app.postNotice(l10n.paletteNotSaved, error: true);
      return false;
    }
    _app.notifyDocumentChanged();
    return true;
  }

  Future<KeptPalette?> _writeLibrary(BridgePalette palette, {String? path}) {
    final done = Completer<KeptPalette?>();
    _waiting++;
    _saving = _saving.then((_) async {
      try {
        final kept = KeptPalette.library(await saveLibraryPalette(
            path: _renamed[path] ?? path, palette: palette));
        if (path != null) _follow(path, kept);
        done.complete(kept);
      } catch (_) {
        _app.postNotice(l10n.paletteNotSaved, error: true);
        done.complete(null);
      }
      if (--_waiting == 0) {
        _renamed.clear();
        _ui.presetsChanged.value++;
      }
    });
    return done.future;
  }

  void _follow(String path, KeptPalette kept) {
    final now = kept.key;
    final was = _renamed[path] ?? path;
    if (now == was) return;
    _renamed.updateAll((_, to) => to == was ? now : to);
    _renamed[was] = now;
    if (_hidden.remove(was)) _ui.workspace.hiddenPalettes = _hidden..add(now);
    if (_ui.workspace.pickerPalette == was) _ui.workspace.pickerPalette = now;
    if (!mounted) return;
    setState(() => _library = [
          for (final p in _library)
            if (p.path == was)
              KeptPalette.library(
                  BridgeLibraryPalette(path: now, palette: p.palette))
            else
              p
        ]);
  }

  Future<bool> _addNamed(String name, List<BridgeSwatch> colours,
      {required bool library}) async {
    final among = library ? await palettesInLibrary() : _project;
    if (!mounted) return false;
    final same = paletteNamed(name, among);
    if (same == null) {
      return await _add(freshPalette(name, colours), library: library) != null;
    }
    final project = _app.project;
    final answer = await askSamePalette(context, name);
    if (!mounted || answer == null) return false;
    if (!library && _app.project != project) return false;
    if (answer == SamePalette.keepBoth) {
      final beside = freshPalette(nameBeside(name, among), colours);
      return await _add(beside, library: library) != null;
    }
    final now = same.palette.holding(colours);
    if (same.path case final path?) {
      return await _writeLibrary(now, path: path) != null;
    }
    return _writeProject(
        [for (final p in _project) p.key == same.key ? now : p.palette]);
  }

  Future<KeptPalette?> _add(BridgePalette palette,
      {required bool library}) async {
    if (library) return _writeLibrary(palette);
    final kept = _writeProject([for (final p in _project) p.palette, palette]);
    return kept ? KeptPalette.project(palette) : null;
  }

  void _change(KeptPalette was, BridgePalette now) {
    if (was.path case final path?) {
      setState(() => _library = [
            for (final p in _library)
              if (p.path == path)
                KeptPalette.library(
                    BridgeLibraryPalette(path: path, palette: now))
              else
                p
          ]);
      _writeLibrary(now, path: path);
    } else {
      _writeProject([
        for (final p in _project) p.key == was.key ? now : p.palette
      ]);
    }
  }

  Future<bool> _remove(KeptPalette palette) async {
    if (palette.path case final path?) {
      try {
        await deleteLibraryPalette(path: path);
      } catch (_) {
        _app.postNotice(l10n.libraryNotDeleted(palette.name), error: true);
        return false;
      }
      _ui.presetsChanged.value++;
      return true;
    }
    return _writeProject([
      for (final p in _project)
        if (p.key != palette.key) p.palette
    ]);
  }

  String get _freshName {
    final taken = {for (final p in _shown) p.name};
    var number = 1;
    while (taken.contains(l10n.paletteNumber(number))) {
      number++;
    }
    return l10n.paletteNumber(number);
  }

  Future<void> _take(
      Future<List<BridgeSwatch>> Function() read, String name) async {
    final project = _app.project;
    final library = _inLibrary;
    setState(() => _taking = true);
    List<BridgeSwatch>? colours;
    try {
      colours = await read();
    } catch (_) {
      _app.postNotice(l10n.paletteReadFailed, error: true);
    }
    if (!mounted) return;
    setState(() => _taking = false);
    if (colours == null || !library && _app.project != project) return;
    if (colours.isEmpty) {
      _app.postNotice(l10n.paletteNoColours);
      return;
    }
    if (library) {
      await _addNamed(name, colours, library: true);
    } else {
      await _add(freshPalette(name, colours), library: false);
    }
  }

  void _fromFrame() {
    final comp = _ui.selectedComp;
    if (comp == null) return;
    final frame = _ui.playheadFrame.value;
    final (num, den) = _ui.model.fpsExact;
    final clock =
        shortClock(timecodeOfRate(frame + _ui.model.startFrame, num, den));
    _take(
        () => comp.coloursOfFrame(
            frame: frame,
            count: _ui.workspace.frameColours,
            colourView: _ui.colourView),
        '${comp.getSettings().name} $clock');
  }

  Future<void> _fromPictures(DropDoneDetails drop) async {
    setState(() => _dropping = false);
    if (_taking || !_inLibrary && _app.project == null) return;
    for (final path in await droppedPaths(drop.files)) {
      if (!mounted) return;
      final file = path.split(RegExp(r'[/\\]')).last;
      final dot = file.lastIndexOf('.');
      await _take(
          () => coloursOfPicture(path: path, count: _ui.workspace.frameColours),
          dot > 0 ? file.substring(0, dot) : file);
    }
  }

  void _fromComposition() {
    final comp = _ui.selectedComp;
    if (comp == null) return;
    _take(() => comp.coloursInUse(frame: _ui.playheadFrame.value),
        comp.getSettings().name);
  }

  Future<void> _rename(KeptPalette palette) async {
    final name = await askThemeName(context,
        title: l10n.rename,
        suggested: palette.name,
        confirm: l10n.rename,
        label: l10n.name);
    if (!mounted || name == null || name.trim().isEmpty) return;
    _change(palette, palette.palette.named(name.trim()));
  }

  void _named(KeptPalette palette, String name) {
    setState(() => _naming = null);
    if (name.trim().isEmpty || name.trim() == palette.name) return;
    _change(palette, palette.palette.named(name.trim()));
  }

  Future<void> _delete(KeptPalette palette) async {
    if (palette.inLibrary &&
        !await askBefore(
            context, l10n.paletteDeleteQuestion(palette.name), l10n.delete)) {
      return;
    }
    if (mounted) await _remove(palette);
  }

  Future<void> _send(KeptPalette palette, {required bool move}) async {
    final kept = await _addNamed(palette.name, palette.colours,
        library: !palette.inLibrary);
    if (kept && move && mounted) await _remove(palette);
  }

  BridgeSwatch _swatch(PickedColour colour, [String name = '']) => BridgeSwatch(
      r: colour.r, g: colour.g, b: colour.b, a: 1, name: name);

  void _use(PickedColour colour) {
    if (!giveColour(_ui, colour)) _app.postNotice(l10n.paletteNoProperty);
  }

  void _hide(KeptPalette palette) {
    setState(() {
      if (!_hidden.remove(palette.key)) _hidden.add(palette.key);
    });
    _ui.workspace.hiddenPalettes = _hidden;
  }

  void _resize(KeptPalette palette, int index, int by) {
    final colours = [...palette.colours];
    final size = (colours[index].size + by).clamp(1, largestSwatch);
    if (size == colours[index].size) return;
    colours[index] = colours[index].sized(size);
    _change(palette, palette.palette.holding(colours));
  }

  void _setColour(KeptPalette palette, int index, PickedColour colour) {
    _live = null;
    final colours = [...palette.colours];
    final was = colours[index];
    colours[index] = _swatch(colour, was.name).sized(was.size);
    _change(palette, palette.palette.holding(colours));
  }

  void _addColour(KeptPalette palette) {
    final last = palette.colours.lastOrNull;
    setState(() => _opening = (palette.key, palette.colours.length));
    _change(
        palette,
        palette.palette.holding([
          ...palette.colours,
          _swatch(last == null
              ? const PickedColour(1, 1, 1)
              : PickedColour(last.r, last.g, last.b))
        ]));
    WidgetsBinding.instance
        .addPostFrameCallback((_) => _opened.currentState?.open());
  }

  Future<void> _nameColour(KeptPalette palette, int index) async {
    final name = await askThemeName(context,
        title: l10n.rename,
        suggested: palette.colours[index].name,
        confirm: l10n.rename,
        label: l10n.name);
    if (!mounted || name == null) return;
    final colours = [...palette.colours];
    colours[index] = colours[index].named(name.trim());
    _change(palette, palette.palette.holding(colours));
  }

  void _drop(_SwatchDrag drag, KeptPalette onto, int at) {
    final colour = drag.from.colours[drag.index];
    final colours = [...onto.colours];
    if (drag.from.key == onto.key) {
      colours.removeAt(drag.index);
      colours.insert(at.clamp(0, colours.length), colour);
    } else {
      colours.insert(at, colour);
    }
    _change(onto, onto.palette.holding(colours));
  }

  List<Widget> _menu(KeptPalette palette, VoidCallback close) {
    Widget row(String id, String label, VoidCallback? run) =>
        commandRow(label, run, close, id: 'palette-menu-$id');
    final there = palette.inLibrary && _app.project == null;
    return [
      row('rename', l10n.renameEllipsis, () => _rename(palette)),
      row(
          'duplicate',
          l10n.menuDuplicate,
          () => _add(freshPalette(_freshName, palette.colours),
              library: palette.inLibrary)),
      const MenuDivider(),
      row(
          'copy',
          palette.inLibrary
              ? l10n.paletteCopyToProject
              : l10n.paletteCopyToLibrary,
          there ? null : () => _send(palette, move: false)),
      row(
          'move',
          palette.inLibrary
              ? l10n.paletteMoveToProject
              : l10n.paletteMoveToLibrary,
          there ? null : () => _send(palette, move: true)),
      const MenuDivider(),
      row('delete', l10n.delete, () => _delete(palette)),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DropTarget(
      onDragEntered: (_) => setState(() => _dropping = true),
      onDragExited: (_) => setState(() => _dropping = false),
      onDragDone: _fromPictures,
      child: Container(
      color: t.m.panel,
      foregroundDecoration: BoxDecoration(
        border: _dropping ? Border.all(color: t.m.drop, width: 1.5) : null,
        color: _dropping ? t.m.drop.withValues(alpha: 0.1) : null,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(6, 5, 6, 5),
            child: LayoutBuilder(
              builder: (context, box) => EdgeFade(
                child: SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  child: ConstrainedBox(
                    constraints: BoxConstraints(minWidth: box.maxWidth),
                    child: _bar(t),
                  ),
                ),
              ),
            ),
          ),
          SizedBox(height: 1, child: ColoredBox(color: t.hairline)),
          Expanded(child: _list(t)),
        ],
      ),
      ),
    );
  }

  Widget _bar(LumitTheme t) {
    Widget home(bool library, String label) => SegmentOption(
          key: ValueKey(library ? 'palettes-library' : 'palettes-project'),
          active: _inLibrary == library,
          horizontalPadding: 8,
          onTap: () {
            _ui.workspace.paletteLibrary = library;
            setState(() => _inLibrary = library);
          },
          child: Text(label,
              style: t.small.copyWith(
                  color: _inLibrary == library
                      ? t.textPrimary
                      : t.textSecondary)),
        );
    return ListenableBuilder(
      listenable: _ui.model,
      builder: (context, _) {
        final held = _inLibrary || _app.project != null;
        final takes = held && !_taking && _ui.selectedComp != null;
        return Row(
            mainAxisSize: MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
          Segment(tall: 22, children: [
            home(false, l10n.panelProject),
            home(true, l10n.assetsLibrary),
          ]),
          const SizedBox(width: 8),
          Row(mainAxisSize: MainAxisSize.min, children: [
          if (!_using) ...[
          LumitTooltip(
            message: l10n.paletteCount,
            child: SizedBox(
              width: 34,
              child: DragValueField(
                key: const ValueKey('palettes-count'),
                value: _ui.workspace.frameColours,
                min: 2,
                max: 16,
                speed: 0.1,
                onChanged: (v) =>
                    setState(() => _ui.workspace.frameColours = v.toInt()),
                stageLive: false,
              ),
            ),
          ),
          const SizedBox(width: 2),
          GradeIconButton(
            key: const ValueKey('palettes-frame'),
            glyph: LumitIcons.snapshot,
            tip: l10n.paletteFromFrame,
            onPressed: takes ? _fromFrame : null,
          ),
          GradeIconButton(
            key: const ValueKey('palettes-composition'),
            glyph: LumitIcons.composition,
            tip: l10n.paletteFromComposition,
            onPressed: takes ? _fromComposition : null,
          ),
          GradeIconButton(
            key: const ValueKey('palettes-new'),
            glyph: LumitIcons.addEffect,
            tip: l10n.paletteNew,
            onPressed: held
                ? () => _add(freshPalette(_freshName, const []),
                    library: _inLibrary)
                : null,
          ),
          ],
          GradeIconButton(
            key: const ValueKey('palettes-use'),
            glyph: _using ? LumitIcons.eyedropperOn : LumitIcons.eyedropper,
            tip: l10n.paletteUse,
            active: _using,
            onPressed: () {
              _ui.workspace.paletteUse = !_using;
              setState(() {
                _using = !_using;
                _naming = null;
              });
            },
          ),
          ]),
        ]);
      },
    );
  }

  Widget _list(LumitTheme t) {
    final shown = [
      for (final p in _shown)
        if (!_using || !_hidden.contains(p.key)) p
    ];
    return EdgeFade(
      axis: Axis.vertical,
      child: ListView.builder(
        key: ValueKey(_inLibrary),
        primary: false,
        padding: const EdgeInsets.fromLTRB(8, 4, 8, 8),
        itemCount: shown.length,
        itemBuilder: (context, i) => _palette(t, shown[i]),
      ),
    );
  }

  Widget _palette(LumitTheme t, KeptPalette palette) => GradeMenu(
        key: ValueKey('palette-${palette.key}'),
        rows: (close) => _menu(palette, close),
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 5),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(children: [
                Expanded(
                  child: _naming == palette.key
                      ? FxRenameField(
                          initial: palette.name,
                          width: double.infinity,
                          onDone: (name) => _named(palette, name),
                          onCancel: () => setState(() => _naming = null))
                      : GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onDoubleTap: () =>
                              setState(() => _naming = palette.key),
                          child: Text(palette.name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: t.body.copyWith(color: t.textPrimary)),
                        ),
                ),
                if (!_using) TwirlSweep(
                  open: !_hidden.contains(palette.key),
                  onToggle: () => _hide(palette),
                  child: GradeIconButton(
                    key: ValueKey('palette-shown-${palette.key}'),
                    glyph: _hidden.contains(palette.key)
                        ? LumitIcons.hidden
                        : LumitIcons.visible,
                    tip: l10n.paletteShown,
                    onPressed: () => _hide(palette),
                  ),
                ),
                Builder(
                  builder: (anchor) => GradeIconButton(
                    key: ValueKey('palette-more-${palette.key}'),
                    glyph: LumitIcons.more,
                    tip: l10n.textMore,
                    onPressed: () {
                      final box = anchor.findRenderObject()! as RenderBox;
                      GradeMenu.show(
                          context,
                          box.localToGlobal(Offset(0, box.size.height)),
                          (close) => _menu(palette, close));
                    },
                  ),
                ),
              ]),
              const SizedBox(height: 4),
              Wrap(spacing: 4, runSpacing: 4, children: [
                for (var i = 0; i < palette.colours.length; i++)
                  _colour(t, palette, i),
                if (!_using && palette.colours.length < 64) _plus(t, palette),
              ]),
            ],
          ),
        ),
      );

  Widget _target(KeptPalette palette, int at, Widget child) =>
      DragTarget<_SwatchDrag>(
        onWillAcceptWithDetails: (d) =>
            d.data.from.key != palette.key || d.data.index != at,
        onAcceptWithDetails: (d) => _drop(d.data, palette, at),
        builder: (context, over, _) =>
            DropZone(lit: over.isNotEmpty, child: child),
      );

  Widget _colour(LumitTheme t, KeptPalette palette, int index) {
    final kept = palette.colours[index];
    final now = switch (_live) {
      (final key, final at, final colour)
          when key == palette.key && at == index =>
        colour,
      _ => PickedColour(kept.r, kept.g, kept.b),
    };
    final hex = '#${formatHex(now.clipped)}';
    final motion = ThemeScope.of(context).motion.makeRoom;
    return TweenAnimationBuilder<Size?>(
      tween: SizeTween(end: _using ? Size.square(_board * kept.size) : _chip),
      duration: motion.duration,
      curve: motion.curve,
      builder: (context, size, _) => _target(
      palette,
      index,
      LiftDraggable<_SwatchDrag>(
        data: _SwatchDrag(palette, index),
        feedback: Container(
          width: size!.width,
          height: size.height,
          decoration: BoxDecoration(
            color: now.clipped,
            borderRadius: BorderRadius.circular(t.tokens.rSm),
          ),
        ),
        child: LumitTooltip(
          message: kept.name.isEmpty ? hex : '${kept.name} $hex',
          child: GestureDetector(
            onSecondaryTapDown: (d) => showColourWellMenu(
              context,
              d.globalPosition,
              current: now,
              onPicked: (colour) => _setColour(palette, index, colour),
              more: [
                if (_using && kept.size < largestSwatch)
                  (
                    'bigger',
                    l10n.paletteBigger,
                    () => _resize(palette, index, 1)
                  ),
                if (_using && kept.size > 1)
                  (
                    'smaller',
                    l10n.paletteSmaller,
                    () => _resize(palette, index, -1)
                  ),
                ('name', l10n.renameEllipsis, () => _nameColour(palette, index)),
                (
                  'remove',
                  l10n.paletteRemoveColour,
                  () => _change(palette,
                      palette.palette.holding([...palette.colours]..removeAt(index)))
                ),
              ],
            ),
            child: _using ? _tile(t, palette, index, now, size) : ColourSwatchButton(
              key: ValueKey('palette-colour-${palette.key}-$index'),
              picker: _opening == (palette.key, index) ? _opened : null,
              colour: now.clipped,
              initial: now,
              rowMenu: true,
              size: size,
              onPreview: (colour) =>
                  setState(() => _live = (palette.key, index, colour)),
              onPicked: (colour) => _setColour(palette, index, colour),
            ),
          ),
        ),
      ),
      ),
    );
  }

  Widget _tile(LumitTheme t, KeptPalette palette, int index, PickedColour colour,
          Size size) =>
      GestureDetector(
        key: ValueKey('palette-use-${palette.key}-$index'),
        behavior: HitTestBehavior.opaque,
        onTap: () => _use(colour),
        child: HoverMark(
          swells: true,
          builder: (context, lit) => Container(
            width: size.width,
            height: size.height,
            decoration: BoxDecoration(
              color: colour.clipped,
              borderRadius: BorderRadius.circular(t.tokens.rSm),
              border: Border.all(color: swatchEdge(t, lit)),
            ),
          ),
        ),
      );

  Widget _plus(LumitTheme t, KeptPalette palette) => _target(
        palette,
        palette.colours.length,
        LumitTooltip(
          message: l10n.paletteAddColour,
          child: GestureDetector(
            key: ValueKey('palette-add-${palette.key}'),
            behavior: HitTestBehavior.opaque,
            onTap: () => _addColour(palette),
            child: HoverMark(
              swells: true,
              builder: (context, lit) => Container(
                width: _chip.width,
                height: _chip.height,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: t.surface0,
                  borderRadius: BorderRadius.circular(t.tokens.rSm),
                  border: Border.all(color: swatchEdge(t, lit)),
                ),
                child: Text('+',
                    style: t.small.copyWith(
                        color: Color.lerp(t.textMuted, t.textPrimary, lit))),
              ),
            ),
          ),
        ),
      );
}
