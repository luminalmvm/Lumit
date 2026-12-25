import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/layer.dart';
import '../src/rust/api/template/media_library.dart';
import '../state/ui_state.dart';
import '../widgets/controls.dart' show ThemeScope;
import 'waveform_frb.dart' show WaveformStyle;
import 'source_waveform.dart';
import 'timeline_source_wave.dart' show SourceWavePainter;
import 'timeline_clip.dart' show clipWaveInk;
import 'timeline_extras_frb.dart' show timelineAudioTint;

class MediaWaveform extends StatefulWidget {
  final String path;
  final double seconds;
  const MediaWaveform({super.key, required this.path, required this.seconds});
  @override
  State<MediaWaveform> createState() => _MediaWaveformState();
}

class _MediaWaveformState extends State<MediaWaveform>
    with SingleTickerProviderStateMixin {
  late final SourceWaveViews _views;
  @override
  void initState() {
    super.initState();
    _views =
        SourceWaveViews(SourceWaveStore.of(context.read<LumitUiState>()), this);
  }

  final _columns = ValueNotifier<SourceWaveQuery?>(null);
  static int _reading = 0;
  static final _pending = <_MediaWaveformState, VoidCallback>{};
  static void _drain() {
    while (_reading < 2 && _pending.isNotEmpty) {
      _pending.remove(_pending.keys.first)!();
    }
  }

  Object? _request;

  @override
  void dispose() {
    _pending.remove(this);
    _views.dispose();
    _columns.dispose();
    super.dispose();
  }

  void _read(int buckets, WaveformStyle style) {
    final path = widget.path;
    final seconds = widget.seconds;
    final request = (path, seconds, buckets, style.needsBands);
    if (_request == request) return;
    _request = request;
    if (path.isEmpty || seconds <= 0 || !seconds.isFinite) return;
    final parts = (seconds / 60).ceil();
    final count = math.max(1, (buckets / parts).ceil());
    final total = count * parts;
    Float32List? values;
    void read(int index) {
      if (!mounted || _request != request) return;
      _pending[this] = () async {
        _reading++;
        try {
          final page = await sourceWaveform(
              path: path,
              startSeconds: seconds * index / parts,
              endSeconds: seconds * (index + 1) / parts,
              buckets: count,
              stereo: true,
              multiwave: style.needsBands);
          if (!mounted || _request != request || page.buckets != count) return;
          final groups = page.bands * page.channels;
          final data = values ??= (Float32List(total * 3 * groups)
            ..fillRange(0, total * 3 * groups, double.nan));
          if (data.length != total * 3 * groups) return;
          for (int group = 0; group < groups; group++) {
            final start = 3 * (group * total + index * count);
            data.setRange(
                start, start + count * 3, page.values, group * count * 3);
          }
          final wave = BridgeAudioPeaks(
              durationSeconds: seconds,
              startSeconds: 0,
              endSeconds: seconds,
              bands: page.bands,
              channels: page.channels,
              buckets: total,
              values: data);
          _columns.value = WaveformWindow(wave).columns;
          if (index + 1 < parts) read(index + 1);
        } catch (_) {
          return;
        } finally {
          _reading--;
          _drain();
        }
      };
      scheduleMicrotask(_drain);
    }

    read(0);
  }

  @override
  Widget build(BuildContext context) {
    final theme = ThemeScope.of(context).theme;
    final style = context.select<LumitUiState, WaveformStyle>(
        (ui) => WaveformStyle.fromSettings(ui.workspace.interface));
    return RepaintBoundary(child: LayoutBuilder(builder: (context, box) {
      final width = box.maxWidth;
      if (width <= 0 || !width.isFinite || widget.seconds <= 0) {
        return const SizedBox.shrink();
      }
      _read((width / 64).ceil().clamp(1, 64) * 128, style);
      return CustomPaint(
          painter: SourceWavePainter(
              views: _views,
              id: 'source',
              row: 'source',
              scroll: null,
              contentLeft: 0,
              start: 0,
              end: width,
              step: widget.seconds / width,
              gainDb: 0,
              colour: clipWaveInk(theme.m, timelineAudioTint(theme, 6)),
              colours: theme.waveform,
              style: style,
              columns: _columns));
    }));
  }
}
