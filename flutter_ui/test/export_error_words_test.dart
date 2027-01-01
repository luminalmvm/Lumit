import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/export_queue_rows.dart';

void main() {
  test('an export error is shown without the engine\'s own codes', () {
    const denied = 'AVERROR(-13): `Permission denied`';
    for (final (error, words) in [
      ('ffmpeg: writing to the file: $denied', 'Permission denied'),
      ('ffmpeg: $denied', 'Permission denied'),
      (
        'Could not write a (2).png: ffmpeg: opening the file: $denied; '
            'Could not write b.mov: ffmpeg: no ProRes encoder linked',
        'Could not write a (2).png: Permission denied; '
            'Could not write b.mov: no ProRes encoder linked'
      ),
      (
        'ffmpeg: keeping a GIF frame: The disk is full. (os error 112)',
        'The disk is full'
      ),
      (
        'Could not replace shot.mp4: Access is denied. (os error 5). '
            'The export was saved as shot_1.mp4',
        'Could not replace shot.mp4: Access is denied. '
            'The export was saved as shot_1.mp4'
      ),
      (
        'export writer: ffmpeg: sending a frame: '
            'Send frame to a codec context failed. (-22)',
        'sending a frame: Send frame to a codec context failed'
      ),
      ('Could not fit in 3 MB', 'Could not fit in 3 MB'),
    ]) {
      expect(exportErrorWords(error), words);
    }
  });
}
