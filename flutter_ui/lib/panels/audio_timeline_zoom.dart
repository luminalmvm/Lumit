import 'dart:math' show max, min;

import 'waveform_frb.dart';

/// The engine's finest summary block, in samples. Closer in than a block a
/// column, a wave's peaks are read off the samples themselves.
const double _finestBlock = 256;

/// Whether a wave drawn at [secondsPerPixel] can show the three-band stack.
/// Closer in, the bands are the filtered signal itself, three thin wavering
/// lines rather than a picture of the sound, so the full-range wave is drawn.
bool waveBandsResolve(double secondsPerPixel) =>
    secondsPerPixel * waveSampleRate >= _finestBlock;

/// [request]'s buckets, never more than it holds samples. Closer in than a
/// sample a bucket most buckets catch none, and the wave is drawn as a comb.
int waveBuckets(WaveformRequest request) => min(request.buckets,
    max(1, ((request.endSeconds - request.startSeconds) * waveSampleRate).floor()));
