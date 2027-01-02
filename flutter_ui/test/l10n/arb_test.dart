
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// The longest a tooltip may be, in words.
///
/// **There is no exception list, and one may not be added**. This file
/// used to keep nine names that were allowed a sentence each — the cache
/// meters, the playback modes, the Flow switches, the preview-view badge —
/// under docs/07-UI-SPEC.md §13.2's reserved "rich" tooltip. The reservation is
/// withdrawn: a tooltip is a name, so the same limit holds for every one of
/// them. A string that will not fit belongs in a settings row's own line, in an
/// empty state, or nowhere.
///
/// The limit is **two**, which is what docs/07-UI-SPEC.md §13.2 and
/// docs/15-DESIGN.md both say — "one or two words, never more".
/// It stood at five here for as long as the copy did, so the gate agreed with
/// the older rule and let a sentence through as long as it was a short one.
/// A shortcut no longer fits beside the name; the keymap teaches those, and
/// the toolbar still appends the live chord to the tool's own label, which is
/// composed in code and not a string in this file.
const _tooltipWordLimit = 2;

/// docs/01-GLOSSARY.md §9, as it applies to what the user reads. `render` is
/// missing on purpose: it is banned only for writing a file, and the Timeline's
/// render-time column and the Viewer's render stages are the legitimate sense.
const _banned = {
  'track': 'layer',
  'velocity': 'speed',
  'time remap': 'Retime',
  'time-remap': 'Retime',
  'CTI': 'playhead',
};

/// Strings where a banned word is not the banned *sense*, or is the
/// glossary's own scoped exception.
///
/// The glossary bans "track" where Lumit means a **layer**. It says nothing
/// about tracking as a verb (§9), and these are features whose names contain
/// it: following a camera, following motion, and the matte that After Effects
/// calls a track matte.
///
/// The Audio timeline and Cut timeline panels are the two places a row is
/// called a track in what the user reads (docs/01-GLOSSARY.md), so those
/// panels' own strings are the exception the glossary already grants.
const _bannedWordIsAnotherSense = {
  'menuTrackCamera',
  'menuTrackMatte',
  'toolCameraPan',
  'fxCameraTrack',
  'fxPlanarTrack',
  'fxTrackPoints',
  'gradeTrack',
  'gradeTrackBack',
  'gradeTrackForwards',
  'columnTrack',
  'cutRefusedOverlap',
  'keyCutEveryTrackAtThePlayhead',
  'keyMoveClipsUpATrack',
  'keyMoveClipsDownATrack',
  'keyMinimiseEveryTrackOrRestoreThem',
  'cutRefusedLocked',
  'cutRefusedWrongLayer',
  'clipColourFromTrack',
  'cutSelectTrack',
  'cutTrackHeightWheel',
  'cutInsertAudioTrack',
  'cutInsertVideoTrack',
  'cutMicTarget',
  'cutMicDifferentLayer',
  'keyNewSequenceLayer',
  'keyNewAudioLayer',
  'cutSoundOnItsOwnTrack',
  'cutNewVideoDestination',
  'cutNewAudioDestination',
  'captionsUseTrackStyle',
  'keyTrackTool',
  'toolTrackPoint',
  'trackPoints',
  'trackForwards',
  'trackBackwards',
  'trackAndAttach',
  'trackAll',
  'trackOnLayer',
  'toolTrackSurface',
  'trackAndPin',
  'trackSurfaceOnLayer',
};

Map<String, dynamic> _arb() =>
    json.decode(File('lib/l10n/app_en.arb').readAsStringSync())
        as Map<String, dynamic>;

Iterable<MapEntry<String, String>> _messages(Map<String, dynamic> arb) =>
    arb.entries
        .where((e) => !e.key.startsWith('@'))
        .map((e) => MapEntry(e.key, e.value as String));

void main() {
  test('a tooltip is the control name, not a sentence about it', () {
    final long = <String>[];
    var checked = 0;
    for (final m in _messages(_arb())) {
      if (!m.key.startsWith('tip')) continue;
      checked++;
      // A placeholder stands for one word whatever it expands to.
      final words = m.value.replaceAll(RegExp(r'\{\w+\}'), 'x').split(' ');
      if (words.length > _tooltipWordLimit) long.add('${m.key}: "${m.value}"');
    }
    // The walk itself is asserted: a renamed prefix would otherwise turn this
    // into a test that checks nothing and passes for ever.
    expect(checked, greaterThan(50), reason: 'the tip* keys were not found');
    expect(
      long,
      isEmpty,
      reason: 'a tooltip is the control\'s name '
          '(docs/07-UI-SPEC.md §13.2) — one word where one will do, and '
          'never more than $_tooltipWordLimit. Shorten these; there is '
          'no exception list to add them to.',
    );
  });

  test('every string tells the translator where it appears', () {
    final arb = _arb();
    final undescribed = <String>[];
    for (final m in _messages(arb)) {
      final meta = arb['@${m.key}'] as Map<String, dynamic>?;
      final description = meta?['description'] as String?;
      if (description == null || description.trim().length < 10) {
        undescribed.add(m.key);
      }
    }
    expect(
      undescribed,
      isEmpty,
      reason: 'The description is shown beside the string and is all the '
          'context a translator gets. Say where it appears and what '
          'constrains it.',
    );
  });

  test('the copy uses the glossary words', () {
    final wrong = <String>[];
    for (final m in _messages(_arb())) {
      if (_bannedWordIsAnotherSense.contains(m.key)) continue;
      for (final entry in _banned.entries) {
        final pattern =
            RegExp('\\b${RegExp.escape(entry.key)}\\b', caseSensitive: false);
        if (pattern.hasMatch(m.value)) {
          wrong.add('${m.key} says "${entry.key}" — say "${entry.value}"');
        }
      }
    }
    expect(wrong, isEmpty,
        reason: 'docs/01-GLOSSARY.md §9 is binding for copy');
  });
}
