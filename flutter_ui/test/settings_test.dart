
import 'dart:convert';
import 'dart:io' hide Platform;
import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/icons/icon_style.dart';
import 'package:lumit_flutter/panels/easing_curve.dart';
import 'package:lumit_flutter/state/custom_easings.dart';
import 'package:lumit_flutter/state/settings.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// A settings file of this test's own, never the developer's real one — every
/// setter calls `save()`, and the store is machine state a test must not reach.
String _scratchStore(String name) =>
    '${Directory.systemTemp.path}${Platform.pathSeparator}'
    'lumit-test-$name${Platform.pathSeparator}workspace.json';

void main() {
  /// The scale rebase's one migration. `ui_scale` held the whole scale; the
  /// user's own factor is now `ui_scale_user`, drawn over the ×1.1
  /// presentation baseline. A file from before the rebase must come back the
  /// same *size* it was — which means a smaller number, exactly once, and
  /// never again.
  group('the scale rebase', () {
    test('a stored scale from before the baseline divides by it once', () {
      final old = InterfaceSettings.fromJson(const {'ui_scale': 1.0});
      expect(old.uiScale, closeTo(1 / uiScaleBaseline, 1e-9));
      expect(effectiveUiScale(old.uiScale), closeTo(1.0, 1e-9));

      final again = InterfaceSettings.fromJson(old.toJson());
      expect(again.uiScale, closeTo(old.uiScale, 1e-9));
    });
  });

  /// The rebuild's own guard: the Settings window was taken apart and
  /// put back to a new drawing, and the one thing that must not have happened
  /// is a setting quietly going missing. Every field of the interface settings
  /// is moved off its default here and read back, so a field dropped from the
  /// form — or from `toJson` — fails this rather than being noticed by a user
  /// whose preference stopped surviving a restart.
  test('every interface setting survives the file', () {
    final all = InterfaceSettings(
      chromeLabels: ChromeLabels.words,
      transitionSeconds: .5,
      modelDevice: 'cpu',
      speechModel: 'nano',
      cutSilence: (threshold: -36, minimum: .3, before: .1, after: .2),
      commandBox: false,
      iconSet: IconSet.engraved,
      language: 'de',
      uiScale: 1.25,
      showTooltips: false,
      transformInEffectControls: true,
      retimeOpensToSpeed: true,
      retimeInSeconds: true,
      streamsArrival: StreamsArrival.split,
      cutTracksAnyOrder: true,
      playheadStaysOnStop: true,
      wheelZoomAtPlayhead: true,
      pasteLayersAtOriginalTime: true,
      multiwaveWaveforms: false,
      reduceTransparency: true,
      waveformsFromBottom: true,
      combineWaveformChannels: true,
      waveformScale: WaveformScale.logarithmic,
      showToneMap: true,
      boxSelect: BoxSelect.crossing,
      invertOrbitAcross: true,
      invertOrbitUpDown: true,
      hideControlsWhilePlaying: true,
      easingInPopup: true,
      layerNamesOnBars: true,
      markerLines: false,
      wheelLoopsTabs: true,
      timeInFrames: true,
      cutAutoRipple: true,
      cutVegasDrags: true,
      cutAutoCrossfade: true,
      cutSpeedLines: true,
      cutDefaultTransition: 'iris_wipe',
      cutFreezeSeconds: 3,
      retimeHoldSeconds: 4,
      retimeRampTo: 50,
      retimeRampFrames: 24,
      retimeRampInSeconds: true,
      retimeRampEase: 'smooth',
      cutFreezeKeepsSound: true,
      cutHeadWidth: 240,
      cutVideoFraction: .7,
      quantiseSound: false,
      projectThumbnails: true,
      timelineMinimap: true,
      compact: true,
      viewerBars: ViewerBars.bottom,
      toolBarPosition: ToolBarPosition.left,
      toolOptionsBeside: true,
      rangeSliders: false,
      rightClickOpensNodeSearch: true,
      tabOpensNodeSearch: false,
      shiftAOpensNodeSearch: false,
      wireStyle: WireStyle.angled,
      room: LanternRoom.night,
      labelCase: LabelCase.lower,
      peakHoldSeconds: 10,
      viewerGuidesLocked: true,
      viewerRulerPercent: true,
      alignToFirstPicked: true,
      transcriptPauseMs: 800,
      transcriptFollow: false,
      transcriptShowRemoved: true,
      transcriptShowPauses: false,
      transcriptTextSize: 16,
      transcriptHesitations: false,
      transcriptPhrases: true,
      transcriptRepeats: false,
      transcriptRetakes: true,
      transcriptSkipTight: false,
      transcriptLongerThanMs: 1500,
      transcriptShortenToMs: 400,
      transcriptLift: true,
      newKeyframes: NewKeyframes.hold,
    );
    final back = InterfaceSettings.fromJson(all.toJson());
    expect(back.language, 'de');
    expect(back.uiScale, 1.25);
    expect(back.showTooltips, isFalse);
    expect(back.transformInEffectControls, isTrue);
    expect(back.retimeOpensToSpeed, isTrue);
    expect(back.retimeInSeconds, isTrue);
    expect(back.streamsArrival, StreamsArrival.split);
    expect(back.cutTracksAnyOrder, isTrue);
    expect(back.playheadStaysOnStop, isTrue);
    expect(back.wheelZoomAtPlayhead, isTrue);
    expect(back.pasteLayersAtOriginalTime, isTrue);
    expect(back.multiwaveWaveforms, isFalse);
    expect(back.reduceTransparency, isTrue);
    expect(back.waveformsFromBottom, isTrue);
    expect(back.combineWaveformChannels, isTrue);
    expect(back.waveformScale, WaveformScale.logarithmic);
    expect(back.showToneMap, isTrue);
    expect(back.boxSelect, BoxSelect.crossing);
    expect(back.invertOrbitAcross, isTrue);
    expect(back.invertOrbitUpDown, isTrue);
    expect(back.hideControlsWhilePlaying, isTrue);
    expect(back.easingInPopup, isTrue);
    expect(back.layerNamesOnBars, isTrue);
    expect(back.markerLines, isFalse);
    expect(back.wheelLoopsTabs, isTrue);
    expect(back.timeInFrames, isTrue);
    expect(back.cutAutoRipple, isTrue);
    expect(back.cutVegasDrags, isTrue);
    expect(back.cutAutoCrossfade, isTrue);
    expect(back.cutSpeedLines, isTrue);
    expect(back.cutDefaultTransition, 'iris_wipe');
    expect(back.cutFreezeSeconds, 3);
    expect(back.retimeHoldSeconds, 4);
    expect(back.retimeRampTo, 50);
    expect(back.retimeRampFrames, 24);
    expect(back.retimeRampInSeconds, isTrue);
    expect(back.retimeRampEase, 'smooth');
    expect(back.cutFreezeKeepsSound, isTrue);
    expect(back.cutHeadWidth, 240);
    expect(back.cutVideoFraction, .7);
    expect(back.quantiseSound, isFalse);
    expect(back.projectThumbnails, isTrue);
    expect(back.timelineMinimap, isTrue);
    expect(back.compact, isTrue);
    expect(back.viewerBars, ViewerBars.bottom);
    expect(back.toolBarPosition, ToolBarPosition.left);
    expect(back.toolOptionsBeside, isTrue);
    expect(back.rangeSliders, isFalse);
    expect(back.rightClickOpensNodeSearch, isTrue);
    expect(back.tabOpensNodeSearch, isFalse);
    expect(back.shiftAOpensNodeSearch, isFalse);
    expect(back.wireStyle, WireStyle.angled);
    expect(back.room, LanternRoom.night);
    expect(back.labelCase, LabelCase.lower);
    expect(back.peakHoldSeconds, 10);
    expect(back.viewerGuidesLocked, isTrue);
    expect(back.viewerRulerPercent, isTrue);
    expect(back.alignToFirstPicked, isTrue);
    expect(back.transcriptPauseMs, 800);
    expect(back.transcriptFollow, isFalse);
    expect(back.transcriptShowRemoved, isTrue);
    expect(back.transcriptShowPauses, isFalse);
    expect(back.transcriptTextSize, 16);
    expect(back.transcriptHesitations, isFalse);
    expect(back.transcriptPhrases, isTrue);
    expect(back.transcriptRepeats, isFalse);
    expect(back.transcriptRetakes, isTrue);
    expect(back.transcriptSkipTight, isFalse);
    expect(back.transcriptLongerThanMs, 1500);
    expect(back.transcriptShortenToMs, 400);
    expect(back.transcriptLift, isTrue);
    expect(back.newKeyframes, NewKeyframes.hold);
    expect(back.chromeLabels, ChromeLabels.words);
    expect(back.transitionSeconds, .5);
    expect(back.modelDevice, 'cpu');
    expect(back.speechModel, 'nano');
    expect(back.cutSilence, all.cutSilence);
    expect(back.commandBox, isFalse);
    expect(back.iconSet, IconSet.engraved);
    // Every field is one of the above: a new one added without a line here is
    // a setting nothing checks survives the file.
    expect(all.toJson().keys.length, 79);
  });

  // The whole first-run rule in two lines: no file means ask, a file means
  // do not. Anything else — a `Workspace` built by a test, a corrupt file —
  // counts as "do not", or the screen appears where it has no business.
  test('only a missing settings file counts as a first run', () {
    expect(Workspace().firstRunDone, isTrue,
        reason: 'a Workspace built directly is not a first run');

    final missing = _scratchStore('missing');
    File(missing).parent.createSync(recursive: true);
    if (File(missing).existsSync()) File(missing).deleteSync();
    Workspace.storeOverride = missing;
    expect((Workspace()..load()).firstRunDone, isFalse);

    final corrupt = _scratchStore('corrupt');
    File(corrupt).parent.createSync(recursive: true);
    File(corrupt).writeAsStringSync('{ this is not json');
    Workspace.storeOverride = corrupt;
    expect((Workspace()..load()).firstRunDone, isTrue,
        reason: 'a corrupt file belongs to somebody who already uses Lumit');

    Workspace.storeOverride = null;
  });

  test('two windows keep each other\'s settings', () {
    Workspace.storeOverride = _scratchStore('two-windows');
    addTearDown(() => Workspace.storeOverride = null);
    final store = File(Workspace.storeOverride!);
    if (store.existsSync()) store.deleteSync();
    Workspace()
      ..load()
      ..save();
    final one = Workspace()..load();
    final other = Workspace()..load();
    one
      ..shareUsage = false
      ..interface.showTooltips = false
      ..interface.language = 'de'
      ..save();
    other
      ..tourDone = true
      ..interface.wheelZoomAtPlayhead = true
      ..save()
      ..save();
    one.save();
    final read = Workspace()..load();
    expect(read.shareUsage, isFalse);
    expect(read.interface.showTooltips, isFalse);
    expect(read.interface.language, 'de');
    expect(read.tourDone, isTrue);
    expect(read.interface.wheelZoomAtPlayhead, isTrue);
  });

  test('two windows keep each other\'s saved items', () {
    Workspace.storeOverride = _scratchStore('two-windows-items');
    addTearDown(() => Workspace.storeOverride = null);
    final store = File(Workspace.storeOverride!);
    if (store.existsSync()) store.deleteSync();
    CustomEasings.reload();
    final start = Workspace()..load();
    start.savedExpressions.addAll({'Both': 'time', 'Gone': 'time'});
    start.favouriteEffects.addAll({'blur', 'glow'});
    start.rememberProject('/both.lum');
    final one = Workspace()..load();
    final other = Workspace()..load();
    one.savedExpressions
      ..['Mine'] = 'wiggle(1, 2)'
      ..remove('Gone');
    one.favouriteEffects
      ..add('flow')
      ..remove('blur');
    one.rememberProject('/mine.lum');
    other.savedExpressions
      ..['Theirs'] = 'random()'
      ..['Both'] = 'time * 2';
    other.favouriteEffects.add('levels');
    other.rememberProject('/projects/autosaves/theirs.autosave-1.lum');
    other.rememberProject('/theirs.lum');
    one.save();
    final read = Workspace()..load();
    expect(read.savedExpressions,
        {'Both': 'time * 2', 'Mine': 'wiggle(1, 2)', 'Theirs': 'random()'});
    expect(read.favouriteEffects, {'flow', 'glow', 'levels'});
    expect(read.recentProjects,
        unorderedEquals(['/mine.lum', '/theirs.lum', '/both.lum']));

    final curve = EasingCurve(0.1, 0.2, 0.3, 0.4);
    CustomEasings.add('First', curve);
    final file = CustomEasings.storeFile();
    file.writeAsStringSync(jsonEncode([
      SavedEasing('First', curve).toJson(),
      SavedEasing('Second', curve).toJson(),
    ]));
    CustomEasings.add('Third', curve);
    CustomEasings.reload();
    expect([for (final e in CustomEasings.all) e.name],
        ['First', 'Second', 'Third']);
  });

  test('a caption style moved to Presets stays moved with two windows open',
      () {
    Workspace.storeOverride = _scratchStore('two-windows-captions');
    addTearDown(() => Workspace.storeOverride = null);
    File(Workspace.storeOverride!)
      ..createSync(recursive: true)
      ..writeAsStringSync(jsonEncode({
        'caption_styles': [
          {'name': 'Mine', 'look': <String, dynamic>{}}
        ]
      }));
    final one = Workspace()..load();
    final other = Workspace()..load();
    one
      ..pendingCaptionStyles.clear()
      ..save();
    other.save();
    expect((Workspace()..load()).pendingCaptionStyles, isEmpty);
  });

  test('an answered first run survives a restart', () {
    final path = _scratchStore('restart');
    File(path).parent.createSync(recursive: true);
    if (File(path).existsSync()) File(path).deleteSync();
    Workspace.storeOverride = path;

    final first = Workspace()..load();
    expect(first.firstRunDone, isFalse);
    first.setEditingStyle(speedGraph: true);

    final second = Workspace()..load();
    expect(second.firstRunDone, isTrue);
    expect(second.interface.retimeOpensToSpeed, isTrue);
    Workspace.storeOverride = null;
  });

  test('adaptive chosen since the reset survives the next launch', () {
    final ws = Workspace()..performance.playback = PlaybackMode.adaptive;
    final back = Workspace()..applyJson(Map<String, dynamic>.from(ws.toJson()));
    expect(back.performance.playback, PlaybackMode.adaptive);
  });

  test('workspace JSON round-trips appearance and settings', () {
    final ws = Workspace();
    ws.colorScheme = LumitColorScheme.gruvboxDark;
    ws.themeShape = ThemeShape.lantern;
    ws.accentOverride = const Color(0xff804060);
    ws.animationLevel = AnimationLevel.minimal;
    ws.performance.playback = PlaybackMode.everyFrame;
    ws.lastProjectPath = 'C:/edit/last.lum';
    ws.shareName = 'Ada';
    ws.shareHosted['a-project'] = '47856/00ff';
    ws.shareOutside = false;
    ws.shareRelay = 'relay.example.org';
    ws.shareUpLimit = 500;
    ws.shareTake = false;
    ws.recompose();

    final j = ws.toJson();
    final back = Workspace()..applyJson(Map<String, dynamic>.from(j));
    expect(back.colorScheme, LumitColorScheme.gruvboxDark);
    expect(back.lastProjectPath, 'C:/edit/last.lum');
    expect(back.shareName, 'Ada');
    expect(back.shareHosted, {'a-project': '47856/00ff'});
    expect(back.shareOutside, isFalse);
    expect(back.shareRelay, 'relay.example.org');
    expect((back.shareUpLimit, back.shareDownLimit), (500, 0));
    expect((back.shareGive, back.shareTake), (true, false));
    expect(back.themeShape, ThemeShape.lantern);
    expect(back.animationLevel, AnimationLevel.minimal);
    expect(back.performance.playback, PlaybackMode.everyFrame);
    expect((back.accentOverride!.r * 255).round(), 0x80);
    expect(back.theme.tokens, ShapeTokens.lantern);
    expect((back.theme.accent.r * 255).round(), 0x80);

    final desk = Workspace()
      ..applyJson({
        ...j,
        'theme_shape': 'desk',
        'color_scheme': 'graphite',
        'interface': {'tool_bar_position': 'auto', 'icon_set': 'styleChoice'},
      });
    expect(desk.themeShape, ThemeShape.studio);
    expect(desk.colorScheme, LumitColorScheme.graphite);
    expect(desk.interface.toolBarPosition, ToolBarPosition.left);
    expect(desk.interface.iconSet, IconSet.engraved);
    expect(desk.interface.viewerBars, ViewerBars.deck);
    expect(desk.interface.timelineMinimap, isFalse);
    final lantern = Workspace()
      ..applyJson({
        ...j,
        'interface': {
          'tool_bar_position': 'auto',
          'icon_set': 'styleChoice',
          'viewer_bars': 'auto',
        },
      });
    expect(lantern.interface.toolBarPosition, ToolBarPosition.top);
    expect(lantern.interface.iconSet, IconSet.regular);
    expect(lantern.interface.viewerBars, ViewerBars.deck);
    expect(lantern.interface.timelineMinimap, isTrue);
    expect(lantern.interface.labelCase, LabelCase.sentence);
    final studio = Workspace()
      ..applyJson({...j, 'theme_shape': 'studio', 'interface': <String, dynamic>{}});
    expect(studio.interface.viewerBars, ViewerBars.split);
    expect(studio.interface.timelineMinimap, isFalse);
    expect(Workspace().interface.viewerBars, ViewerBars.split);
    expect(Workspace().interface.timelineMinimap, isFalse);
    expect(Workspace().interface.labelCase, LabelCase.sentence);
  });

  /// **The autosave cadence is settings, not project data** (docs/10
  /// §4): how often this machine copies your work is a property of the machine.
  /// Zero minutes is off and must survive the round trip as zero — a file that
  /// read it back as the default would turn autosave on again behind the user.
  test('the autosave cadence round-trips, including off', () {
    expect(Workspace().autosaveMinutes, 5);
    expect(Workspace().autosaveKeep, 5);
    expect(
        (Workspace()..applyJson(<String, dynamic>{'ui_scale': 1.0}))
            .autosaveMinutes,
        5,
        reason: 'a file written before this field existed gets the default');

    final ws = Workspace()..setAutosave(0, 12);
    final back = Workspace()..applyJson(Map<String, dynamic>.from(ws.toJson()));
    expect(back.autosaveMinutes, 0, reason: 'off stays off');
    expect(back.autosaveKeep, 12);

    // A hand-edited file cannot ask for a negative interval or for no copies
    // at all: one is meaningless and the other is a rotation with nothing in
    // it. Both are clamped rather than refused.
    final edited = Workspace()
      ..applyJson(<String, dynamic>{'autosave_minutes': -3, 'autosave_keep': 0});
    expect(edited.autosaveMinutes, 0);
    expect(edited.autosaveKeep, 1);
  });
}
