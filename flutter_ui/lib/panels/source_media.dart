part of 'viewer_panel_frb.dart';

class _SourceMedia {
  const _SourceMedia(this.ui, this.view, this.facts);

  static const height = 34.0;
  final LumitUiState ui;
  final ViewerSurface view;
  final BridgeMediaInfo facts;

  Widget picture(LumitTheme t, Widget image, bool both) {
    final child = MouseRegion(
      cursor: SystemMouseCursors.grab,
      child: Listener(behavior: HitTestBehavior.opaque, child: image),
    );
    return _drag(
        t,
        BridgeSourceStreams.all,
        Semantics(
            label: both ? l10n.sourceDragBoth : l10n.sourceDragVideo,
            child: child));
  }

  Widget buttons(LumitTheme t, {required bool video, required bool audio}) {
    final waveform = !video || view.sourceWaveform;
    Widget option(BridgeSourceStreams stream) {
      final sound = stream == BridgeSourceStreams.audio;
      final active = sound == waveform;
      final tip = sound ? l10n.sourceDragAudio : l10n.sourceDragVideo;
      return LumitTooltip(
        message: tip,
        child: _drag(
            t,
            stream,
            MouseRegion(
              cursor: SystemMouseCursors.grab,
              child: SegmentOption(
                active: active,
                focusable: true,
                onTap: () => ui.showSourceWaveform(view, sound),
                child: glyph.LumitIcon(
                  sound ? LumitIcons.audioFile : LumitIcons.footage,
                  size: 19,
                  colour: active ? t.accent : t.textSecondary,
                  semanticLabel: tip,
                ),
              ),
            )),
      );
    }

    return Segment(tall: height, children: [
      if (video) option(BridgeSourceStreams.video),
      if (audio) option(BridgeSourceStreams.audio),
    ]);
  }

  Widget _drag(LumitTheme t, BridgeSourceStreams streams, Widget child) {
    if (ui.selectedComp == null) return child;
    final stream = ui.sourcePlacement(view, facts, streams: streams);
    final label = ui.sourceNameOf(view);
    final library = view.library;
    final item = ui.footageOf(view);
    if (library == null && item == null) return child;
    final data = library != null
        ? LibraryDragData([library.path], const [], label,
            seconds: LumitUiState.markedSeconds(stream.trim, facts),
            sourceDrag: stream)
        : FootageDragData([item!], label, sourceDrag: stream);
    return LiftDraggable<Object>(
      key: ValueKey('source-drag-${streams.name}'),
      data: data,
      clickable: streams != BridgeSourceStreams.all,
      feedback: FloatSurface(
          child: Padding(
        padding: const EdgeInsets.all(6),
        child: Row(mainAxisSize: MainAxisSize.min, children: [
          if (streams != BridgeSourceStreams.audio)
            glyph.LumitIcon(LumitIcons.footage, colour: t.textSecondary),
          if (streams == BridgeSourceStreams.audio ||
              streams == BridgeSourceStreams.all && facts.audioCodec != null)
            glyph.LumitIcon(LumitIcons.audioFile, colour: t.textSecondary),
          const SizedBox(width: 6),
          ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 200),
              child: Text(label,
                  maxLines: 1, overflow: TextOverflow.ellipsis, style: t.body)),
        ]),
      )),
      child: child,
    );
  }
}
