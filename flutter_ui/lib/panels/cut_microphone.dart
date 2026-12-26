part of 'cut_timeline_panel_frb.dart';

extension _CutMicrophoneControls on _CutTimelinePanelFrbState {
  bool _micTarget(CutTrack track) => !kIsWeb && track.sound && !track.layerWave;

  void _toggleMicrophone(
      LumitUiState ui, CompositionReference comp, CutTrack track) {
    if (_microphone.recording && _microphone.layer == track.entry.layer) {
      unawaited(_microphone.stop());
    } else {
      unawaited(_microphone.start(
          context.read<LumitState>(), ui, comp, track.entry.layer));
    }
  }

  Widget _micButton(LumitTheme t, LumitUiState ui, CompositionReference comp,
      CutTrack track) {
    return ListenableBuilder(
      listenable: _microphone,
      builder: (context, _) {
        final active =
            _microphone.recording && _microphone.layer == track.entry.layer;
        final enabled = !_microphone.busy &&
            (active ||
                !_microphone.recording && !track.entry.info.switches.locked);
        final label = active ? l10n.cutMicStop : l10n.cutMicRecord;
        return SizedBox(
          width: switchCellWidth,
          child: LumitTooltip(
            message: label,
            child: Semantics(
              label: label,
              child: HouseButton(
                key: ValueKey('ctl-mic-${track.id}'),
                frameless: true,
                padding: EdgeInsets.zero,
                onPressed:
                    enabled ? () => _toggleMicrophone(ui, comp, track) : null,
                child: glyph.LumitIcon(
                    active ? LumitIcons.stop : LumitIcons.microphone,
                    size: iconSize,
                    colour: active ? t.error : t.textSecondary),
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _micStatus(LumitTheme t) => microphoneStatus(_microphone, t, keyPrefix: 'ctl');
}
