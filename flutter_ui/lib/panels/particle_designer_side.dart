part of 'particle_designer.dart';

const Map<String, _Tab?> _groupTabs = {
  'Overall': _Tab.emitter,
  'Bake': null,
  'Emitter': _Tab.emitter,
  'Timing': _Tab.emitter,
  'Emitter motion': _Tab.emitter,
  'Converge': _Tab.emitter,
  'Pattern': _Tab.emitter,
  'Circle and sphere': _Tab.emitter,
  'Shot': _Tab.emitter,
  'Arc': _Tab.emitter,
  'Layer emission': _Tab.emitter,
  'Particle': _Tab.particle,
  'Grain': _Tab.particle,
  'Burning': _Tab.particle,
  'Splitting': _Tab.particle,
  'Shed grains': _Tab.particle,
  'Ribbons': _Tab.particle,
  'Patchy fade': _Tab.particle,
  'Sprite': _Tab.particle,
  'Flakes': _Tab.particle,
  'Rotation': _Tab.particle,
  'Over life': _Tab.particle,
  'Variation': _Tab.particle,
  'Trails': _Tab.particle,
  'Event': _Tab.particle,
  'Second event': _Tab.particle,
  'Motion': _Tab.motion,
  'Wind': _Tab.motion,
  'Turbulence': _Tab.motion,
  'Force': _Tab.motion,
  'Second force': _Tab.motion,
  'Third force': _Tab.motion,
  'Flock': _Tab.motion,
  'Edges': _Tab.motion,
  'Atmosphere': _Tab.motion,
  'Floor': _Tab.motion,
  'Layers to hit': _Tab.motion,
  'Reflections': _Tab.look,
  'Floor glow': _Tab.look,
  'Lit particles': _Tab.look,
  'Colour and light': _Tab.look,
  'Heat': _Tab.look,
  'Twinkle': _Tab.look,
  'By speed': _Tab.look,
  'Time and quality': _Tab.camera,
  'Lens': _Tab.lens,
};

final Map<String, _Tab> _rowTabs = () {
  final out = <String, _Tab>{
    'in_scene': _Tab.camera,
    'colour_mixing': _Tab.look,
    'particle_blend': _Tab.look,
    'seed': _Tab.emitter,
    'composite_on_original': _Tab.look,
    for (final id in ['mix', 'blend', 'matte', 'matte_invert', 'matte_channel'])
      id: _Tab.look,
  };
  _Tab? tab;
  for (final g in cachedListParameterGroups('particulate')) {
    if (_groupTabs.containsKey(g.label) && _groupTabs[g.label] == null) {
      continue;
    }
    if (g.label.isNotEmpty) tab = _groupTabs[g.label] ?? tab;
    final into = tab;
    if (into == null) continue;
    for (final p in g.params) {
      out.putIfAbsent(p, () => into);
    }
  }
  return out;
}();

Set<String> _tabRows(_Tab tab) => {
      for (final e in _rowTabs.entries)
        if (e.value == tab) e.key,
    };

const List<String> _lifeCurves = ['size_over_life', 'life_opacity'];
const List<String> _lifeColours = [
  'birth_colour',
  'second_colour',
  'third_colour',
  'death_colour',
];

extension _Side on _ParticleDesignerState {
  bool _groupOpen(String path, bool collapsed) =>
      _openGroups.contains(path) ? collapsed : !collapsed;

  void _toggleGroup(String path, bool collapsed) => _redraw(() {
        if (!_openGroups.remove(path)) _openGroups.add(path);
      });

  List<Widget> _section(BridgeEffectInstanceInfo of, Set<String> shown) {
    if (shown.isEmpty) return const [];
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final all = {for (final p in cachedListParameters('particulate')) p.id};
    return effectRowsFor(
      info: of,
      values: _values[of.id] ?? const {},
      hide: all.difference(shown),
      layer: widget.layer,
      comp: widget.comp,
      allLayers: ui.model.layers,
      frame: _frame,
      onSeek: _seek,
      onWrite: (e, p, v) => _set(e, p, v),
      onLive: (e, p, v) => _set(e, p, v, live: true),
      onWritePair: (e, values) => _edit(() {
        _dragging = false;
        _values[e]?.addAll(values);
      }, joined: _joins(e)),
      onTogglePair: _togglePair,
      onSwapColours: _swapColours,
      isGroupOpen: _groupOpen,
      onToggleGroup: _toggleGroup,
    );
  }

  List<Widget> _rowsOfTab() {
    final info = _info;
    final head = _systems.firstOrNull;
    if (info == null || head == null) return const [];
    final rows = _tabRows(_tab);
    if (info.id == head.id) {
      return _section(info, rows.difference(const {'atmosphere_shared'}));
    }
    final inAir = _values[info.id]?['atmosphere_shared'] ==
        const BridgeEffectValue.bool(true);
    final scene = {...particulateShared, ...particulateAir};
    final own = rows
        .difference(particulateShared)
        .difference(inAir ? particulateAir : const <String>{});
    return [
      ..._section(info, own),
      ..._section(head, rows.intersection(scene)),
    ];
  }

  void _copyTabTo(UuidValue to) {
    final from = _values[_system];
    if (from == null) return;
    final rows = _tabRows(_tab).difference(particulateShared);
    _edit(() {
      for (final id in rows) {
        if (from[id] case final v?) _values[to]?[id] = v;
      }
    });
  }

  Widget _tabsPane(LumitTheme t) {
    final locked = _locked.contains(_tab);
    final others = [
      for (final (i, s) in _systems.indexed)
        if (s.id != _system) (s, i),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: dialogTabs<_Tab>(
            t,
            tabs: [for (final tab in _Tab.values) (tab, _tabName(tab))],
            current: _tab,
            onPick: (tab) => _redraw(() => _tab = tab),
            keyPrefix: 'particle-designer',
            tabMark: (tab) => tab == _tab
                ? Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      LumitTooltip(
                        message: locked
                            ? l10n.particleUnlockTab
                            : l10n.particleLockTab,
                        child: HouseButton(
                          key: const ValueKey('particle-designer-lock'),
                          small: true,
                          frameless: true,
                          padding: const EdgeInsets.all(1),
                          onPressed: () => _redraw(() {
                            if (!_locked.remove(_tab)) _locked.add(_tab);
                          }),
                          child: glyph.LumitIcon(
                              locked ? LumitIcons.lock : LumitIcons.unlocked,
                              size: 9,
                              colour: locked ? t.textPrimary : t.textMuted),
                        ),
                      ),
                      if (others.isNotEmpty)
                        Builder(
                          builder: (button) => LumitTooltip(
                            message: l10n.particleCopyTabTo,
                            child: HouseButton(
                              key: const ValueKey('particle-designer-copy'),
                              small: true,
                              frameless: true,
                              padding: const EdgeInsets.all(1),
                              onPressed: () => _copyMenu(button, others),
                              child: glyph.LumitIcon(LumitIcons.more,
                                  size: 9, colour: t.textMuted),
                            ),
                          ),
                        ),
                    ],
                  )
                : _locked.contains(tab)
                    ? glyph.LumitIcon(LumitIcons.lock,
                        size: 8, colour: t.textMuted)
                    : null,
          ),
        ),
        Expanded(
          child: SingleChildScrollView(
            key: ValueKey<String>('particle-designer-rows-$_tab-$_system'),
            padding: const EdgeInsets.fromLTRB(4, 4, 8, 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: _rowsOfTab(),
            ),
          ),
        ),
      ],
    );
  }

  void _copyMenu(
      BuildContext button, List<(BridgeEffectInstanceInfo, int)> others) {
    final box = button.findRenderObject();
    if (box is! RenderBox) return;
    showMenuAt<void>(
      context: context,
      position: box.localToGlobal(Offset(0, box.size.height)),
      rows: (close) => [
        MenuHeading(l10n.particleCopyTabTo),
        for (final (s, i) in others)
          MenuRow(
            key: ValueKey<String>('particle-designer-copy-${s.id}'),
            onPressed: () {
              close(null);
              _copyTabTo(s.id);
            },
            child: Text(systemName(s, i)),
          ),
      ],
    );
  }

  Widget _lifeStrip(LumitTheme t) {
    final id = _system;
    final values = _values[id] ?? const <String, BridgeEffectValue>{};
    final params = {
      for (final p in cachedListParameters('particulate')) p.id: p,
    };
    final curves = [
      for (final k in _lifeCurves)
        if (params[k] case final p?) p,
    ];
    return SizedBox(
      height: 132,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (curves.isNotEmpty)
            CurveChannelEditor(
              key: ValueKey<String>('particle-designer-curves-$id'),
              keyPrefix: 'particle-designer-curves',
              labels: [for (final p in curves) engineLabel(p.label)],
              curves: [
                for (final p in curves)
                  switch (values[p.id]) {
                    BridgeEffectValue_Curve(:final field0) =>
                      curvePointsOf(field0),
                    _ => curveIdentity,
                  },
              ],
              rests: [
                for (final p in curves)
                  if (p.kind case BridgeParamKind_Curve(:final default_))
                    curvePointsOf(default_)
                  else
                    curveIdentity,
              ],
              resetTip: l10n.tipResetCurve,
              plotSize: 120,
              onLive: (c, points) =>
                  _set(id, curves[c].id, curveValue(points), live: true),
              onCommit: (c, points) =>
                  _set(id, curves[c].id, curveValue(points)),
            ),
          const SizedBox(width: 16),
          Expanded(child: _ramp(t, id, values, params)),
        ],
      ),
    );
  }

  double _at(BridgeScalar s) => scalarValueAt(s, widget.comp, _frame) ?? 0;

  BridgeColourRgba _colour(BridgeEffectValue? v) => switch (v) {
        BridgeEffectValue_Colour(:final field0) => BridgeColourRgba(
            r: _at(field0.r), g: _at(field0.g), b: _at(field0.b), a: 1),
        _ => const BridgeColourRgba(r: 1, g: 1, b: 1, a: 1),
      };

  double _percent(BridgeEffectValue? v) => switch (v) {
        BridgeEffectValue_Float(:final field0) => _at(field0),
        _ => 0,
      };

  Widget _ramp(
      LumitTheme t,
      UuidValue id,
      Map<String, BridgeEffectValue> values,
      Map<String, BridgeParamInfo> params) {
    if (!_lifeColours.every(params.containsKey)) return const SizedBox.shrink();
    final off = disabledParams('particulate', values);
    final shown = [
      for (var i = 0; i < 4; i++)
        if (!off.contains(_lifeColours[i])) i,
    ];
    if (shown.isEmpty) return const SizedBox.shrink();
    final stops = [
      0.0,
      _percent(values['second_colour_at']),
      _percent(values['third_colour_at']),
      100.0,
    ];
    final colours = [for (final k in _lifeColours) _colour(values[k])];
    final ramp = GradientRamp(
      start: RampStop(position: 0, colour: colours[shown.first]),
      end: RampStop(position: 100, colour: colours[shown.last]),
      between: [
        for (final i in shown)
          if (i != 0 && i != 3)
            RampStop(position: stops[i], colour: colours[i]),
      ],
      choice: switch (values['colour_mixing']) {
        BridgeEffectValue_Choice(:final field0) => field0.toInt(),
        _ => 0,
      },
      project: rampMixing(
              Provider.of<LumitUiState>(context, listen: false), widget.layer)
          .project,
    );
    const bar = 16.0;
    const handle = 12.0;
    return LayoutBuilder(builder: (context, c) {
      final width = c.maxWidth - handle;
      void slide(int i, double dx) {
        final row = i == 1 ? 'second_colour_at' : 'third_colour_at';
        final was = values[row];
        if (was is! BridgeEffectValue_Float) return;
        final v =
            stops[i] = (stops[i] + dx / width * 100).clamp(0.0, 100.0);
        _set(
            id,
            row,
            BridgeEffectValue.float(
                scalarWithValueAt(was.field0, v, widget.comp, _frame)),
            live: true);
      }

      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const SizedBox(height: 22),
          SizedBox(
            height: bar + handle + 4,
            child: Stack(
              children: [
                Positioned(
                  left: handle / 2,
                  right: handle / 2,
                  top: 0,
                  height: bar,
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(t.tokens.rSm),
                    child: CustomPaint(
                        painter: GradientRampPainter(ramp: ramp, theme: t)),
                  ),
                ),
                for (final i in shown)
                  Positioned(
                    left: stops[i] / 100 * width,
                    top: bar + 2,
                    width: handle,
                    height: handle,
                    child: Builder(
                      builder: (stop) => LumitTooltip(
                        message: engineLabel(params[_lifeColours[i]]!.label),
                        child: GestureDetector(
                          supportedDevices: dragDevices,
                          key: ValueKey<String>('particle-designer-stop-$i'),
                          behavior: HitTestBehavior.opaque,
                          onTap: () => _pickColour(
                              stop,
                              id,
                              _lifeColours[i],
                              values[_lifeColours[i]],
                              params[_lifeColours[i]]!),
                          dragStartBehavior: DragStartBehavior.down,
                          onHorizontalDragUpdate: i == 0 || i == 3
                              ? null
                              : (d) => slide(i, d.delta.dx),
                          onHorizontalDragEnd: i == 0 || i == 3
                              ? null
                              : (_) {
                                  _redraw(() => _dragging = false);
                                  _requestPreview();
                                },
                          child: Container(
                            decoration: BoxDecoration(
                              shape: BoxShape.circle,
                              color: PickedColour(colours[i].r, colours[i].g,
                                      colours[i].b)
                                  .onScreen
                                  .clipped,
                              border: Border.all(color: t.textPrimary),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ],
      );
    });
  }

  Future<void> _pickColour(BuildContext at, UuidValue id, String row,
      BridgeEffectValue? value, BridgeParamInfo param) async {
    final box = at.findRenderObject();
    if (box is! RenderBox || value is! BridgeEffectValue_Colour) return;
    final c = value.field0;
    final (min, max) = switch (param.kind) {
      BridgeParamKind_Colour(:final min, :final max) => (min, max),
      _ => (0.0, 1.0),
    };
    BridgeEffectValue valueOf(PickedColour p) {
      final c = switch (_values[id]?[row]) {
        BridgeEffectValue_Colour(:final field0) => field0,
        _ => value.field0,
      };
      BridgeScalar to(BridgeScalar was, double v) => scalarWithValueAt(
          was, v.clamp(min, max).toDouble(), widget.comp, _frame);
      return BridgeEffectValue.colour(BridgeColour(
          r: to(c.r, p.r), g: to(c.g, p.g), b: to(c.b, p.b), a: c.a));
    }

    await showColourPicker(
      context: at,
      position: box.localToGlobal(Offset(0, box.size.height + 4)),
      initial: PickedColour(_at(c.r), _at(c.g), _at(c.b)),
      scale: ColourScale.unit,
      min: min,
      max: max,
      linear: true,
      onPreview: (p) => _set(id, row, valueOf(p), live: true),
      onCommit: (p) => _set(id, row, valueOf(p)),
    );
  }
}
