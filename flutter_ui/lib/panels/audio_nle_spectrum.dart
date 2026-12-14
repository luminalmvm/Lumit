part of 'cut_timeline_panel_frb.dart';

extension _AudioNleSpectrum on _CutTimelinePanelFrbState {
  Widget _spectrum(
      CutTrack track, TimelineAxis axis, double fps, double height, ClipLook look) {
    if (fps <= 0 || axis.perFrame <= 0) return const SizedBox.shrink();
    final step = 1 / (axis.perFrame * fps);
    final top = cutClipInset + audioClipHeader;
    final bottom = height - cutClipInset;
    return IgnorePointer(
      child: SizedBox(
        width: axis.width,
        height: height,
        child: ListenableBuilder(
          listenable: Listenable.merge([_hLane, _drag]),
          builder: (context, _) {
            final position = positionOf(_hLane);
            final from = position?.pixels ?? 0;
            final to = from + (position?.viewportDimension ?? _laneViewport);
            final layer = track.entry.layer;
            final info = track.entry.info;
            final media = context.read<LumitState>().itemsRevision;
            final (first, last) = track.window(
                axis.frameAtExact(from).floor(), axis.frameAtExact(to).ceil());

            Widget lane({
              required String id,
              required double left,
              required double width,
              required double origin,
              required Object content,
              required Future<BridgeSpectrogram> Function(WaveformRequest) read,
              int? index,
            }) {
              final a = max(from, left);
              final b = min(to, left + width);
              if (b <= a || bottom <= top || width <= clipEdgeWidth) {
                return const SizedBox.shrink();
              }
              final request = WaveformRequest.forView(
                startSeconds: origin + (a - left) * step,
                endSeconds: origin + (b - left) * step,
                pixels: b - a,
              );
              if (request == null) return const SizedBox.shrink();
              final round = Radius.circular(look.m.timeline.barRadius);
              final seams = track.throughAt;
              return Positioned(
                key: ValueKey('ctl-spectral-$id'),
                left: left,
                top: top,
                width: width,
                height: bottom - top,
                child: ClipRRect(
                  borderRadius: BorderRadius.only(
                    bottomLeft: index != null && seams[index] ? Radius.zero : round,
                    bottomRight: index != null && index + 1 < seams.length && seams[index + 1]
                        ? Radius.zero : round,
                  ),
                  child: _TrackSpectrogram(
                    id: id,
                    reads: _spectralReads,
                    request: request,
                    content: content,
                    read: read,
                    origin: origin,
                    step: step,
                    width: width,
                    height: bottom - top,
                  ),
                ),
              );
            }

            Widget clipSpectrum(int index) {
              final clip = track.clips[index];
              final (left, width) = cutPlacedBox(axis, clip, sound: true);
              return lane(
                id: clip.id.toString(),
                index: index,
                left: left,
                width: width,
                origin: rationalSeconds(clip.placeStart),
                content: (
                  media,
                  clip.source,
                  clip.placeStart,
                  clip.placeDuration,
                  clip.sourceIn,
                  clip.sourceOut,
                  clip.retime,
                  clip.waveformStreams?.join(',')
                ),
                read: (request) => layer.clipAudioSpectrogram(
                    clip: clip.id,
                    startSeconds: request.startSeconds,
                    endSeconds: request.endSeconds,
                    columns: request.buckets),
              );
            }

            return Stack(children: [
              if (track.layerWave)
                lane(
                  id: track.id,
                  left: axis.xOf(info.inFrame.toInt()),
                  width: axis.xOf(info.outFrame.toInt()) -
                      axis.xOf(info.inFrame.toInt()),
                  origin: info.inFrame / fps -
                      rationalSeconds(info.span.startOffset),
                  content: (media, info.source, info.span, info.retime),
                  read: (request) => layer.audioSpectrogram(
                      startSeconds: request.startSeconds,
                      endSeconds: request.endSeconds,
                      columns: request.buckets),
                ),
              for (var i = first; i < last; i++)
                if (_drag.value?.clips.contains(track.clips[i].id.toString()) !=
                    true)
                  clipSpectrum(i),
            ]);
          },
        ),
      ),
    );
  }
}

class _TrackSpectrogram extends StatefulWidget {
  const _TrackSpectrogram({
    required this.id,
    required this.reads,
    required this.request,
    required this.content,
    required this.read,
    required this.origin,
    required this.step,
    required this.width,
    required this.height,
  });

  final String id;
  final WaveformReads reads;
  final WaveformRequest request;
  final Object content;
  final Future<BridgeSpectrogram> Function(WaveformRequest) read;
  final double origin, step, width, height;

  @override
  State<_TrackSpectrogram> createState() => _TrackSpectrogramState();
}

class _TrackSpectrogramState extends State<_TrackSpectrogram> {
  BridgeSpectrogram? _grid;
  (Object, WaveformRequest)? _wanted;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  @override
  void didUpdateWidget(_TrackSpectrogram oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.content != widget.content) _grid = null;
    _refresh();
  }

  void _refresh() {
    final wanted = (widget.content, widget.request);
    if (_wanted == wanted) return;
    _wanted = wanted;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _wanted != wanted) return;
      widget.reads.request(widget.id, () => widget.read(wanted.$2), (grid) {
        if (mounted && _wanted == wanted) setState(() => _grid = grid);
      }, onError: () {
        if (mounted && _wanted == wanted) _wanted = null;
      });
    });
  }

  @override
  void dispose() {
    widget.reads.forget(widget.id);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => SpectralLane(
        grid: _grid,
        captionInset: 26,
        originSeconds: widget.origin,
        secondsPerPixel: widget.step,
        left: 0,
        right: widget.width,
        height: widget.height,
      );
}
