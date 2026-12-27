// The Grade panel: the current node of the current shot, as a colourist's
// palettes. Wheels, Adjust, Curves, Qualifier, Windows, Match and Look.
//
// The shot is the clip picked in the Cut timeline, else the selected layer,
// and its grade is the Colour effects in its own stack. A node is one of
// those effects, usually a Correction. Nothing is added until a control is
// touched; the first touch adds Correction 1 in its place, and that and the
// value are one undo step. Effect controls, the Timeline and the Graph panel
// still show the same effects, which is where their keyframes are set; a
// keyed value here takes a key at the playhead, as a keyed row does.

import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/colour.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/grade_groups.dart';
import 'package:lumit_flutter/src/rust/api/grade_lut.dart';
import 'package:lumit_flutter/src/rust/api/grade_shared.dart';
import 'package:lumit_flutter/src/rust/api/grade_versions.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/theme_name_dialog.dart';
import '../state/comp_time.dart';
import '../state/dock.dart';
import '../state/dropper.dart';
import '../state/template_controls.dart' show ControlRow;
import '../state/file_dialogs.dart';
import '../state/grade_engine.dart';
import '../state/grade_target.dart';
import '../state/group_clock.dart' show compFrameOf;
import '../state/staged_edit.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart' show hsvToRgb;
import '../widgets/controls.dart';
import '../widgets/curve_editor.dart';
import '../widgets/drag_escape.dart';
import '../widgets/edge_fade.dart';
import '../widgets/time_readout.dart' show monoSlotWidth;
import 'control_rows.dart' show paramControlRow;
import 'effect_controls_panel_frb.dart' show curveChannelColour;
import 'effect_param_row_frb.dart'
    show
        DropperButton,
        EffectParamRowFrb,
        EffectStackEditor,
        curvePointsOf,
        curveValue,
        defaultEffectValue,
        newExpressionLanguage,
        scalarValueAt;
import 'expression_editor.dart' show expressionTakenOff;
import 'grade_actions.dart';
import 'grade_bars.dart';
import 'grade_clipboard.dart';
import 'grade_controls.dart';
import 'grade_hue_curve.dart';
import 'grade_looks.dart';
import 'grade_range_bar.dart';
import 'grade_warper.dart';
import 'grade_wheel.dart';
import 'keyframe_controls_frb.dart'
    show KeyframeControlsFrb, scalarWithValueAt;
import 'layer_fold_frb.dart' show asOneUndoStep, effectPath;
import 'param_row_menu.dart';
import 'timeline_extras_frb.dart' show Segment, SegmentOption;
import 'viewer_grade.dart' show onGradeClock;
import 'viewer_grade_windows.dart' show gradeWindowStart;

part 'grade_model.dart';
part 'grade_primaries.dart';
part 'grade_hdr.dart';
part 'grade_curves.dart';
part 'grade_qualifier.dart';
part 'grade_windows.dart';
part 'grade_match.dart';
part 'grade_generic.dart';

class GradePanelFrb extends StatefulWidget {
  const GradePanelFrb({super.key});

  @override
  State<GradePanelFrb> createState() => _GradePanelFrbState();
}

class _GradePanelFrbState extends State<GradePanelFrb>
    with
        _GradeModel,
        _GradePrimaries,
        _GradeHdr,
        _GradeCurves,
        _GradeQualifier,
        _GradeWindows,
        _GradeMatch,
        _GradeGeneric {
  StreamSubscription<void>? _changes;

  static const double _wideAt = 1000;

  static const double _stackBelow = 520;

  final Map<GradePage, bool> _open = {GradePage.wheels: true};

  @override
  void initState() {
    super.initState();
    (_followed = ui.grade.shot).addListener(_letGo);
    _changes = app.onChange.listen((_) {
      if (_restage != null) scheduleMicrotask(() => _restage?.call());
    });
  }

  ValueNotifier<GradeShot?>? _followed;
  int _epoch = 0;

  void _closeTouches() {
    _zoneEscape.dispose();
    _zoneHeld = null;
    _editor.clear();
    _restage = null;
    while (_touches > 0) {
      _touches--;
      _touched?.endUndoGroup();
    }
  }

  void _letGo() {
    if (_touches == 0) return;
    _closeTouches();
    _epoch++;
  }

  @override
  void dispose() {
    _followed?.removeListener(_letGo);
    _changes?.cancel();
    _trackStop(quiet: true);
    _beforeTick.cancel();
    _closeTouches();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ui = this.ui;
    final grade = ui.grade;
    return ListenableBuilder(
      listenable: Listenable.merge([
        ui.model,
        grade.shot,
        grade.node,
        grade.page,
        grade.wheelMode,
        grade.scope,
        grade.window,
        grade.matte,
        grade.pick,
        grade.reference,
        ui.selectedLayers,
        ui.cutClips,
        ui.playheadFrame,
      ]),
      builder: (context, _) {
        final t = ThemeScope.of(context).theme;
        final shot = _shot;
        final enabled =
            shot != null && ui.selectedComp != null && _gradeable(shot);
        return LayoutBuilder(
          key: ValueKey(_epoch),
          builder: (context, box) {
            final wide = box.maxWidth >= _wideAt;
            if (wide &&
                (!enabled || _onCorrection) &&
                _wheelMode != GradeWheelMode.hdr) {
              return _split(t, box.biggest, enabled);
            }
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _header(t, enabled),
                Expanded(
                  child: GradeMenu(
                    rows: _groundMenu,
                    child: Container(
                      color: t.m.panel,
                      child: _single(t, enabled, wide: wide),
                    ),
                  ),
                ),
              ],
            );
          },
        );
      },
    );
  }

  Widget _single(LumitTheme t, bool enabled, {required bool wide}) =>
      LayoutBuilder(builder: (context, box) {
        if (enabled && !_onCorrection) return _scroll(_generic(t));
        final stacked = box.maxWidth < _stackBelow &&
            box.maxHeight > box.maxWidth * 2;
        _room = stacked
            ? null
            : Size(box.maxWidth, box.maxHeight - Segment.height - 16);
        if (stacked) return _scroll(_stacked(t, enabled));
        final picked = ui.grade.page.value;
        final page =
            wide && picked == GradePage.look ? GradePage.match : picked;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _pageBar(t, page, enabled, wide: wide),
            Expanded(
              child: _scroll(
                KeyedSubtree(
                  key: ValueKey<GradePage>(page),
                  child: _page(t, page, enabled, wide: wide),
                ),
              ),
            ),
          ],
        );
      });

  static const double _barHeight = Segment.height + 8;

  Widget _split(LumitTheme t, Size size, bool enabled) {
    final height = size.height - _barHeight;
    final left = math.min(
        _wheelsSideWidth(t, _GradePrimaries._sideWheel(height)),
        size.width * _leftMost);
    final beside = _besideFits(t, left);
    final wheel = _GradePrimaries._sideWheel(beside ? height : height - 32);
    final right = size.width - left - 1;
    _room = Size(right, height);
    final folded = right >= _lookBeside;
    final page = switch (ui.grade.page.value) {
      GradePage.wheels => GradePage.curves,
      GradePage.look when folded => GradePage.match,
      final p => p,
    };
    final leftRows = [..._wheelRows, ..._adjustRows];
    final rightRows = _sideRows(page);
    final pages = [
      GradePage.curves,
      GradePage.qualifier,
      GradePage.windows,
      GradePage.match,
      if (!folded) GradePage.look,
      GradePage.adjust,
    ];
    String label(GradePage p) =>
        p == GradePage.adjust ? l10n.gradeMixer : _pageLabel(p);
    final named = right * 0.4;
    final rule = Container(width: 1, color: t.hairline);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          height: _barHeight,
          color: t.surface1,
          child: Row(
            children: [
              SizedBox(
                width: left,
                child: GradeMenu(
                  rows: (close) => _menuFor(close, rows: leftRows),
                  child: Padding(
                    padding: const EdgeInsets.only(left: gradeInset, right: 4),
                    child: Row(
                      children: [
                        Expanded(child: _modePick(t, enabled)),
                        if (enabled && _anyChanged(leftRows))
                          GradeIconButton(
                            key: const ValueKey('grade-wheels-reset'),
                            glyph: LumitIcons.reset,
                            tip: l10n.gradeResetPage,
                            onPressed: () => _reset(leftRows),
                          ),
                      ],
                    ),
                  ),
                ),
              ),
              rule,
              Expanded(
                child: GradeMenu(
                  rows: (close) => _menuFor(close, rows: rightRows),
                  child: Padding(
                    padding: const EdgeInsets.only(left: gradeInset, right: 4),
                    child: Row(
                      children: [
                        Expanded(
                          child: _pagePick(
                            t,
                            pages,
                            page,
                            enabled,
                            label: label,
                            rows: _sideRows,
                          ),
                        ),
                        ..._pageTools(page, rightRows, enabled),
                        ConstrainedBox(
                          constraints: BoxConstraints(
                              maxWidth:
                                  _pagesNeed(t, pages, label) + named + 60 <=
                                          right
                                      ? named
                                      : right - 170),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Flexible(child: _headerName(t, enabled)),
                              const SizedBox(width: 6),
                              if (enabled) Flexible(child: _chips(t)),
                              ..._headerTools(t, enabled),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
        Expanded(
          child: GradeMenu(
            rows: _groundMenu,
            child: Container(
              color: t.m.panel,
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  SizedBox(
                    width: left,
                    child: _scroll(
                        _wheelsSide(t, enabled, wheel, beside: beside)),
                  ),
                  rule,
                  Expanded(
                    child: _scroll(
                      KeyedSubtree(
                        key: ValueKey<GradePage>(page),
                        child: page == GradePage.adjust
                            ? _mixerPage(t, enabled)
                            : _page(t, page, enabled, wide: folded),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ],
    );
  }

  static const double _leftMost = 0.62, _lookBeside = 700;

  List<String> _sideRows(GradePage p) =>
      p == GradePage.adjust ? _mixerRows : _pageRows(p);

  Widget _scroll(Widget child) => EdgeFade(
        axis: Axis.vertical,
        child: SingleChildScrollView(
          primary: false,
          padding: const EdgeInsets.only(bottom: 8),
          child: child,
        ),
      );

  static String _pageLabel(GradePage p) => switch (p) {
        GradePage.wheels => l10n.gradeWheels,
        GradePage.adjust => l10n.gradeAdjust,
        GradePage.curves => l10n.fxCurves,
        GradePage.qualifier => l10n.gradeQualifier,
        GradePage.windows => l10n.gradeWindows,
        GradePage.match => l10n.gradeMatch,
        GradePage.look => l10n.fxLook,
      };

  List<String> _pageRows(GradePage p) => switch (p) {
        GradePage.wheels => [..._wheelRows, ..._stripRows, ..._hdrRows],
        GradePage.adjust => [..._adjustRows, ..._mixerRows],
        GradePage.curves => _curveRows,
        GradePage.qualifier => [
            for (final id in _schema.keys)
              if (id.startsWith('qual_')) id
          ],
        GradePage.windows => [
            for (final id in _schema.keys)
              if (id.startsWith('win')) id
          ],
        GradePage.match || GradePage.look => const [],
      };

  Widget _page(LumitTheme t, GradePage p, bool enabled, {bool wide = false}) =>
      switch (p) {
        GradePage.wheels => _wheelsPage(t, enabled),
        GradePage.adjust => _adjustPage(t, enabled),
        GradePage.curves => _curvesPage(t, enabled),
        GradePage.qualifier => _qualifierPage(t, enabled),
        GradePage.windows => _windowsPage(t, enabled),
        GradePage.match => wide
            ? Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  for (final (i, label, page) in [
                    (0, l10n.gradeMatch, _matchPage(t, enabled)),
                    (1, l10n.fxLook, _lookPage(t, enabled)),
                  ]) ...[
                    if (i > 0) const SizedBox(width: 12),
                    Flexible(
                      child: ConstrainedBox(
                        constraints:
                            const BoxConstraints(maxWidth: _paletteWidth),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            GradeHeading(
                                label: label, changed: false, onReset: null),
                            page,
                          ],
                        ),
                      ),
                    ),
                  ],
                ],
              )
            : _matchPage(t, enabled),
        GradePage.look => _lookPage(t, enabled),
      };

  static const double _paletteWidth = 440;

  Widget _pageBar(LumitTheme t, GradePage page, bool enabled,
      {required bool wide}) {
    final rows = _pageRows(page);
    return GradeMenu(
      rows: (close) => _menuFor(close, rows: rows),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(gradeInset, 6, 4, 2),
        child: SizedBox(
          height: Segment.height,
          child: Row(
            children: [
              Expanded(
                child: _pagePick(
                  t,
                  [
                    for (final p in GradePage.values)
                      if (!wide || p != GradePage.look) p
                  ],
                  page,
                  enabled,
                  label: _pageLabel,
                  rows: _pageRows,
                ),
              ),
              ..._pageTools(page, rows, enabled),
            ],
          ),
        ),
      ),
    );
  }

  List<Widget> _pageTools(GradePage page, List<String> rows, bool enabled) => [
        if (page == GradePage.qualifier) _highlightButton(enabled),
        if (enabled && _anyChanged(rows))
          GradeIconButton(
            key: const ValueKey('grade-page-reset'),
            glyph: LumitIcons.reset,
            tip: l10n.gradeResetPage,
            onPressed: () => _reset(rows),
          ),
      ];

  static double _pagesNeed(LumitTheme t, List<GradePage> pages,
          String Function(GradePage) label) =>
      pages.fold(
          Segment.height, (sum, p) => sum + _textWidth(t, label(p)) + 27);

  Widget _pagePick(
          LumitTheme t, List<GradePage> pages, GradePage page, bool enabled,
          {required String Function(GradePage) label,
          required List<String> Function(GradePage) rows}) =>
      LayoutBuilder(builder: (context, box) {
        return Align(
          alignment: AlignmentDirectional.centerStart,
          child: _pagesNeed(t, pages, label) > box.maxWidth
              ? BareDropdown<GradePage>(
                  key: const ValueKey('grade-page-menu'),
                  value: page,
                  options: pages,
                  label: label,
                  onChanged: (p) => ui.grade.page.value = p,
                )
              : Segment(children: [
                  for (final p in pages)
                    SegmentOption(
                      key: ValueKey<String>('grade-page-${p.name}'),
                      active: p == page,
                      onTap: () => ui.grade.page.value = p,
                      child: gradeDotted(
                          t,
                          Text(label(p),
                              style: t.small.copyWith(
                                  color: p == page
                                      ? t.textPrimary
                                      : t.textSecondary)),
                          enabled && _anyChanged(rows(p))),
                    ),
                ]),
        );
      });

  static final Map<(String?, double?, String), double> _textWidths = {};

  static double _textWidth(LumitTheme t, String text) =>
      _textWidths.putIfAbsent((t.small.fontFamily, t.small.fontSize, text), () {
        final painter = TextPainter(
          text: TextSpan(text: text, style: t.small),
          textDirection: TextDirection.ltr,
          maxLines: 1,
        )..layout();
        final width = painter.width;
        painter.dispose();
        return width;
      });

  Widget _stacked(LumitTheme t, bool enabled) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final p in GradePage.values) ...[
            GradeMenu(
              rows: (close) => _menuFor(close, rows: _pageRows(p)),
              child: GestureDetector(
                key: ValueKey<String>('grade-twirl-${p.name}'),
                behavior: HitTestBehavior.opaque,
                onTap: () =>
                    setState(() => _open[p] = !(_open[p] ?? false)),
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(4, 8, 4, 2),
                  child: SizedBox(
                    height: 18,
                    child: Row(
                      children: [
                        TwirlTurn(
                          open: _open[p] ?? false,
                          child: LumitIcon(
                              (_open[p] ?? false)
                                  ? LumitIcons.collapse
                                  : LumitIcons.expand,
                              size: 12,
                              colour: t.textMuted),
                        ),
                        const SizedBox(width: 2),
                        Expanded(
                          child: Text(_pageLabel(p),
                              style: t.kicker,
                              maxLines: 1,
                              overflow: TextOverflow.clip),
                        ),
                        if (p == GradePage.qualifier) _highlightButton(enabled),
                        if (enabled && _anyChanged(_pageRows(p)))
                          GradeIconButton(
                            key: ValueKey<String>('grade-reset-${p.name}'),
                            glyph: LumitIcons.reset,
                            tip: l10n.gradeResetPage,
                            onPressed: () => _reset(_pageRows(p)),
                          ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            if (_open[p] ?? false) _page(t, p, enabled),
          ],
        ],
      );

  Widget _header(LumitTheme t, bool enabled) => GradeMenu(
        rows: _groundMenu,
        child: Container(
          height: 26,
          color: t.surface1,
          padding: const EdgeInsets.only(left: gradeInset, right: 4),
          child: Row(
            children: [
              Expanded(child: _headerName(t, enabled)),
              if (enabled)
                Flexible(
                  flex: 3,
                  child: Row(
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: [
                      Flexible(flex: 2, child: _chips(t)),
                      ..._headerTools(t, enabled),
                    ],
                  ),
                ),
            ],
          ),
        ),
      );

  Widget _headerName(LumitTheme t, bool enabled) {
    final shot = _shot;
    final targets = enabled ? _targets.length : 0;
    final scope = enabled ? gradeScopeOf(ui) : null;
    final name = !enabled
        ? ''
        : scope != null
            ? (scope.part == BridgeGradePart.pre
                ? l10n.gradeScopeGroupPre
                : l10n.gradeScopeGroupPost)
        : targets > 1
            ? (shot!.clip == null
                ? l10n.gradeLayerCount(targets)
                : l10n.gradeClipCount(targets))
            : _shotName(shot!);
    return Text(
      name,
      style: t.small.copyWith(color: t.textMuted),
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
    );
  }

  List<Widget> _headerTools(LumitTheme t, bool enabled) => [
        // A group's grade has no versions of its own.
        if (enabled && gradeScopeOf(ui) == null) _versionButton(t),
        if (enabled && _anyPresent)
          Listener(
            onPointerDown: (_) => _beforeDown(),
            onPointerUp: (_) => _beforeUp(),
            onPointerCancel: (_) => _beforeUp(),
            child: GradeIconButton(
              key: const ValueKey('grade-before'),
              // The effect bypass glyph: held, the grade is bypassed. The
              // layer's eye one panel down means hide, which this is not.
              glyph: LumitIcons.bypass,
              tip: l10n.gradeBefore,
              active: _before,
              onPressed: () {},
            ),
          ),
        if (enabled && _anyPresent)
          GradeIconButton(
            key: const ValueKey('grade-reset-all'),
            glyph: LumitIcons.reset,
            tip: l10n.gradeResetAll,
            onPressed: _resetGrade,
          ),
      ];

  Widget _chips(LumitTheme t) {
    final nodes = gradeNumberedOf(_stack);
    final current = _sharedRef ?? _node;
    Widget chip(String key, String label, bool lit, bool off, VoidCallback onTap,
            {String? tip}) =>
        Padding(
          padding: const EdgeInsets.only(left: 2),
          child: LumitTooltip(
            message: tip ?? '',
            child: GestureDetector(
              key: ValueKey<String>(key),
              behavior: HitTestBehavior.opaque,
              onTap: onTap,
              child: HoverMark(
                builder: (context, over) => SelectionFrame(
                  selected: lit,
                  radius: t.m.rAction,
                  child: Container(
                    constraints: const BoxConstraints(minWidth: 18),
                    height: 18,
                    padding: const EdgeInsets.symmetric(horizontal: 5),
                    alignment: Alignment.center,
                    decoration: t.m.raisedBox(
                        context, {if (over > 0.5) WidgetState.hovered}),
                    child: Text(label,
                        style: t.small.copyWith(
                            color: off
                                ? t.textDisabled
                                : lit
                                    ? t.textPrimary
                                    : t.textSecondary)),
                  ),
                ),
              ),
            ),
          ),
        );
    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      reverse: true,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < nodes.length; i++)
            GradeMenu(
              rows: (close) {
                ui.grade.setNode(nodes[i].id);
                return _groundMenu(close);
              },
              child: chip(
                'grade-node-${i + 1}',
                '${i + 1}',
                nodes[i].id == current?.id,
                !nodes[i].enabled,
                () => ui.grade.setNode(nodes[i].id),
                tip: sharedNodeOf(ui, nodes[i].id)?.name ??
                    nodes[i].customName ??
                    engineLabel(_effectLabel(nodes[i].name)),
              ),
            ),
          chip('grade-node-add', '+', false, false,
              () => _addNode(GradeNodeKind.serial),
              tip: l10n.gradeAddSerial),
        ],
      ),
    );
  }

  static final Map<String, String> _effectLabels = {
    for (final e in listEffects()) e.name: e.label,
  };
  static String _effectLabel(String name) => _effectLabels[name] ?? name;

  /// The shot's versions, read once per document revision.
  (int?, String, List<BridgeGradeVersion>)? _versionsRead;

  List<BridgeGradeVersion> get _versions {
    final shot = _shot;
    if (shot == null) return const [];
    final revision = ui.model.revision;
    final held = _versionsRead;
    if (held != null && held.$1 == revision && held.$2 == shot.key) {
      return held.$3;
    }
    List<BridgeGradeVersion> read;
    try {
      read = shot.layer.getGradeVersions(clip: shot.clip);
    } catch (_) {
      read = const [];
    }
    _versionsRead = (revision, shot.key, read);
    return read;
  }

  Widget _versionButton(LumitTheme t) {
    final versions = _versions;
    final live = versions.where((v) => v.live).firstOrNull;
    return Flexible(
      child: Padding(
        padding: const EdgeInsets.only(left: 6),
        child: Builder(builder: (context) {
          return HouseButton(
            key: const ValueKey('grade-version'),
            frameless: true,
            small: true,
            onPressed: () {
              final box = context.findRenderObject()! as RenderBox;
              GradeMenu.show(
                  context,
                  box.localToGlobal(Offset(0, box.size.height + 2)),
                  _versionRows);
            },
            child: Text(
              live?.name ?? l10n.gradeVersionFirst,
              style: t.small.copyWith(color: t.textSecondary),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          );
        }),
      ),
    );
  }

  List<Widget> _versionRows(VoidCallback close) {
    final shot = _shot;
    if (shot == null) return const [];
    final versions = _versions;
    final live = versions.where((v) => v.live).firstOrNull;
    void run(void Function() edit) {
      try {
        edit();
      } catch (_) {
        // The shot went, or refused; the document is as it was.
      }
      _tell();
    }

    return menuGroups([
      [
        for (final v in versions)
          _row('grade-version-${v.id}', v.name, close,
              () => run(() => shot.layer
                  .switchGradeVersion(clip: shot.clip, version: v.id)),
              ticked: v.live),
      ],
      [
        _row('grade-version-new', l10n.gradeVersionNew, close,
            () => run(() => shot.layer.addGradeVersion(clip: shot.clip, copy: false))),
        _row('grade-version-copy', l10n.gradeVersionDuplicate, close,
            () => run(() => shot.layer.addGradeVersion(clip: shot.clip, copy: true))),
        if (live != null)
          _row('grade-version-rename', l10n.renameEllipsis, close,
              () => _renameVersion(shot, live)),
        if (live != null)
          _row('grade-version-delete', l10n.gradeVersionDelete, close,
              () => run(() => shot.layer
                  .deleteGradeVersion(clip: shot.clip, version: live.id))),
      ],
      [
        _row('grade-version-grid', l10n.gradeGridVersions, close,
            () => toggleGradeGrid(ui, GradeGrid.versions),
            enabled: versions.length > 1,
            ticked: ui.grade.grid.value == GradeGrid.versions),
      ],
    ]);
  }

  Future<void> _renameVersion(GradeShot shot, BridgeGradeVersion v) async {
    final name = await askThemeName(context,
        title: l10n.gradeVersionRenameTitle,
        suggested: v.name,
        confirm: l10n.rename,
        label: l10n.name);
    if (name == null || name.trim().isEmpty || !mounted) return;
    try {
      shot.layer
          .renameGradeVersion(clip: shot.clip, version: v.id, name: name.trim());
    } catch (_) {
      return;
    }
    _tell();
  }
}
