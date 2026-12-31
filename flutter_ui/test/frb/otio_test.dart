import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/otio.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  test('an OTIO round trip preserves open edit positions and can be undone',
      () async {
    final dir = Directory.systemTemp.createTempSync('lumit-otio');
    addTearDown(() => dir.deleteSync(recursive: true));
    final input = File('${dir.path}/Input.otio');
    final output = File('${dir.path}/Output.otio');
    final p = freshProject().state.project!;
    final before = p.getItems().length;
    const fps = 30000 / 1001;
    const storedRate = 29.970028570928392;
    Map<String, Object> time(int value) =>
        {'OTIO_SCHEMA': 'RationalTime.1', 'value': value, 'rate': fps};
    Map<String, Object> range(int start, int duration) => {
          'OTIO_SCHEMA': 'TimeRange.1',
          'start_time': time(start),
          'duration': time(duration),
        };
    Map<String, Object> shot(String label, int start, int duration) => {
          'OTIO_SCHEMA': 'Clip.2',
          'name': label,
          'source_range': range(start, duration),
          'active_media_reference_key': 'DEFAULT_MEDIA',
          'media_references': {
            'DEFAULT_MEDIA': {
              'OTIO_SCHEMA': 'ExternalReference.1',
              'target_url': 'Camera One.mov',
              'available_range': range(1000, 960),
            },
          },
        };
    input.writeAsStringSync(jsonEncode({
      'OTIO_SCHEMA': 'Timeline.1',
      'name': 'Edit',
      'global_start_time': time(107892),
      'metadata': {
        'lumit': {'width': 1920, 'height': 1080},
      },
      'tracks': {
        'OTIO_SCHEMA': 'Stack.1',
        'source_range': range(11, 162),
        'markers': [
          {
            'OTIO_SCHEMA': 'Marker.2',
            'name': 'Review',
            'marked_range': range(51, 4),
          },
          {
            'OTIO_SCHEMA': 'Marker.2',
            'name': 'Out',
            'marked_range': range(173, 0),
          },
        ],
        'children': [
          {
            'OTIO_SCHEMA': 'Track.1',
            'name': 'V1',
            'kind': 'Video',
            'source_range': range(23, 173),
            'markers': [
              {
                'OTIO_SCHEMA': 'Marker.2',
                'name': 'Lead',
                'marked_range': range(25, 20),
              },
              {
                'OTIO_SCHEMA': 'Marker.2',
                'name': 'Sync',
                'marked_range': range(55, 0),
              },
            ],
            'children': [
              {'OTIO_SCHEMA': 'Gap.1', 'source_range': range(0, 46)},
              shot('One', 1024, 60),
              {
                'OTIO_SCHEMA': 'Transition.1',
                'transition_type': 'SMPTE_Dissolve',
                'in_offset': time(7),
                'out_offset': time(11),
              },
              shot('Two', 1084, 90),
            ],
          },
          {
            'OTIO_SCHEMA': 'Track.1',
            'name': 'A1',
            'kind': 'Audio',
            'source_range': range(9, 173),
            'children': [
              {'OTIO_SCHEMA': 'Gap.1', 'source_range': range(0, 20)},
              {
                ...shot('Sound', 1024, 162),
                'source_range': {
                  ...range(1024, 162),
                  'start_time': {
                    ...time(1024),
                    'value': 1024 * storedRate / fps,
                    'rate': storedRate,
                  },
                },
              },
            ],
          },
        ],
      },
    }));

    final imported = (await OtioTransfer().readTimeline(
      project: p,
      path: input.path,
    ))!;
    expect(imported.issues.map((issue) => issue.kind),
        contains(BridgeOtioIssueKind.media));

    void check(CompositionReference timeline) {
      final settings = timeline.getSettings();
      expect((settings.fpsNum, settings.fpsDen), (30000, 1001));
      expect(settings.duration, timeline.timeOfFrame(frame: 162));
      expect(timeline.getStartTimecode(), timeline.timeOfFrame(frame: 107892));
      final rows = timeline.getLayers();
      expect(rows.map((layer) => layer.getInfo().name), ['V1', 'A1']);
      final picture = rows.first.getClips();
      final sound = rows.last.getClips().single;
      expect(picture.length, 2);
      expect(picture[0].placeStart, timeline.timeOfFrame(frame: 12));
      expect(picture[0].placeDuration, timeline.timeOfFrame(frame: 71));
      expect(picture[0].sourceIn, timeline.timeOfFrame(frame: 24));
      expect(picture[1].placeStart, timeline.timeOfFrame(frame: 65));
      expect(picture[1].sourceIn, timeline.timeOfFrame(frame: 77));
      expect(picture[1].placeDuration, timeline.timeOfFrame(frame: 97));
      expect(picture.first.source, sound.source);
      expect(sound.sourceIn, timeline.timeOfFrame(frame: 24));
      expect(sound.audible, isTrue);
      expect(picture.first.audible, isFalse);
      final cues = rows.first.getInfo().markers;
      expect(cues.map((cue) => cue.frame), [0, 21]);
      expect(cues.first.marker.durationFrames, 11);
      final marker = timeline.getMarkers().single;
      expect(marker.time, timeline.timeOfFrame(frame: 40));
      expect(marker.durationFrames, 4);
    }

    check(imported.composition);
    final transfer = OtioTransfer();
    final prepared =
        (await transfer.prepareTimeline(composition: imported.composition))!;
    expect(prepared.issues.map((issue) => issue.kind),
        isNot(contains(BridgeOtioIssueKind.picture)));
    expect(output.existsSync(), isFalse);
    expect(
        await transfer.writeTimeline(
            timeline: prepared.timeline, path: output.path),
        isTrue);
    final committed = output.readAsBytesSync();
    transfer.cancel();
    expect(
        await transfer.writeTimeline(
            timeline: prepared.timeline, path: output.path),
        isFalse);
    expect(output.readAsBytesSync(), committed);
    final returned =
        await OtioTransfer().readTimeline(project: p, path: output.path);
    check(returned!.composition);
    p.undo();
    p.undo();
    expect(p.getItems().length, before);
  });
}
