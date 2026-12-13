part of 'cut_timeline_panel_frb.dart';

class _AudioNleMaster {
  _AudioNleMaster(this.panel, this.ui);

  final _CutTimelinePanelFrbState panel;
  final LumitUiState ui;
  final track = MasterTrack();
  MixWaveform get waveform => panel._mix.lane(null);
  late final pass = AutomationPassFeed(ui.playing, ui.playheadFrame);
  final keys = ValueNotifier<Set<String>>({});
  late final AudioMeterFeed meters;
  late final VoidCallback detachMeters;
  CompositionReference? _comp;
  void attach() {
    final (feed, detach) = AudioMeterFeed.attach(
      ui,
      wake: Listenable.merge([ui.playing, ui.playheadFrame]),
      playing: ui.playing,
      follow: true,
    );
    meters = feed;
    detachMeters = detach;
    ui.model.addListener(_modelChanged);
    _modelChanged();
  }

  void _modelChanged() {
    final comp = ui.selectedComp;
    if (_comp != comp) {
      _comp = comp;
      keys.value = {};
    }
    track.readLevel(comp, ui.model.heldRevision);
    panel._queueRefresh();
  }

  void dispose() {
    ui.model.removeListener(_modelChanged);
    detachMeters();
    pass.dispose();
    keys.dispose();
  }

  WaveformStyle get style => WaveformStyle(
        multiwave: false,
        scale: ui.workspace.interface.waveformScale,
        fromBottom: ui.workspace.interface.waveformsFromBottom,
      );

  void _menu(CompositionReference comp, Offset at) => track.showMenu(
        panel.context,
        comp,
        at,
        frame: ui.playheadFrame.value,
        onChanged: panel._afterSound,
      );

  AutomationLane _lane(LumitTheme t) => track.lane(t.density.laneRow, const {});

  Widget outline(LumitTheme t, LumitUiState ui, CompositionReference comp) {
    final lane = _lane(t);
    return Column(children: [
      MasterOutlineRow(
        open: track.open,
        onToggleOpen: () => panel._toggleMasterAutomation(),
        mode: track.mode,
        keyed: track.keyed,
        onMode: (mode) {
          comp.setMasterAutomationMode(mode: mode);
          panel._afterSound();
        },
        onMenu: (at) => _menu(comp, at),
      ),
      SizedBox(height: t.density.laneRow * masterWaveformRows),
      if (track.open)
        AutomationLaneOutline(
          comp: comp,
          lane: lane,
          label: laneLabel(t, lane),
          write: (next) => track.writeLevel(comp, next),
          live: track.target(comp, ui.playing),
          pass: pass,
          valueColumn: const ValueColumn(90, outlineRowTrailing),
          indent: 6,
          selected: false,
          onSelect: () {},
          onSeek: ui.scrubTo,
          onChanged: panel._afterSound,
          onResize: (_) {},
          onResizeStart: () {},
          onResizeReset: () {},
        ),
    ]);
  }

  List<Widget> lanes(LumitTheme t, LumitUiState ui, CompositionReference comp,
      TimelineAxis axis) {
    final fps = ui.model.fps;
    final step =
        axis.perFrame <= 0 || fps <= 0 ? 0.0 : 1 / (axis.perFrame * fps);
    return [
      MasterMonitor(
          track: track,
          feed: meters,
          comp: comp,
          ui: ui,
          onChanged: panel._afterSound),
      MasterWaveformLane(
        waveform: SourceWavePainter(
          views: panel._sourceWaves,
          id: 'master-waveform',
          row: 'master',
          scroll: panel._hLane,
          contentLeft: 0,
          start: axis.xOf(0),
          end: axis.xOf(axis.frames),
          step: step,
          colour: t.waveform.rest,
          full: t.error,
          style: style,
          gainDb: 0,
          pinned: true,
          columns: waveform.columns,
          reveal: waveform.reveal,
        ),
        onMenu: (at) => _menu(comp, at),
      ),
      if (track.open)
        track.laneArea(
          comp,
          ui.playing,
          lane: _lane(t),
          hScroll: panel._hLane,
          axis: axis,
          fps: fps,
          fpsExact: ui.model.fpsExact,
          snapTargets: panel._snapTargets,
          magnet: panel._snap,
          picked: keys,
          onSelectKey: (id, additive) {
            final next = {if (additive) ...keys.value};
            if (!next.add(id)) next.remove(id);
            keys.value = next;
          },
          pass: pass,
          onChanged: panel._afterSound,
        ),
    ];
  }
}
