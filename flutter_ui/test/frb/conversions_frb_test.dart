@Tags(['opens-project'])
library;

import 'dart:io';

import 'package:flutter/gestures.dart' show kDoubleTapTimeout;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/project_panel_frb.dart';
import 'package:lumit_flutter/shell/connection_question.dart';
import 'package:lumit_flutter/src/rust/api/blender.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart';

import 'connections_frb_test.dart' show openFiles, projectWithFiles;
import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('models that came with a project are converted only once allowed',
      (tester) async {
    final folder = Directory.systemTemp.createTempSync('lumit-conversions');
    addTearDown(() => folder.deleteSync(recursive: true));
    final started = File('${folder.path}/started.txt');
    final program = File('${folder.path}/blender')..writeAsStringSync('''
#!/bin/sh
[ "\$1" = --version ] && echo 'Blender 5.0.0' && exit
for out; do case "\$out" in *.blend) file="\$out";; esac; done
echo "\${file##*/}" >> '${started.path}'
printf glTF > "\$out"
''');
    Process.runSync('chmod', ['755', program.path]);
    addTearDown(() => chooseBlender(path: ''));
    final models = [
      for (final name in ['chair', 'table'])
        (File('${folder.path}/$name.blend')..writeAsStringSync('$folder$name'))
            .path
    ];

    final p = freshProject();
    chooseBlender(path: program.path);
    await tester.runAsync(() => forgetComputer(name: 'props.invalid'));
    final path = await projectWithFiles(
        tester, p.state, [...models, r'\\props.invalid\art\lamp.blend']);
    final asked = <int>[];
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      child: Builder(builder: (context) {
        p.state.askConnection = (request) => askConnection(context, request);
        p.state.askConversion = (files) {
          asked.add(files);
          return askConversion(context, files);
        };
        return const ProjectPanelFrb();
      }),
    ));
    await openFiles(tester, p.state, path);
    final connect = find.byKey(const ValueKey('connection-later'));
    final later = find.byKey(const ValueKey('conversion-later'));
    Future<void> shows(Finder what) async {
      await settleFrb(tester, until: () => what.evaluate().isNotEmpty);
      expect(what, findsOneWidget);
    }

    await shows(connect);
    expect(asked, isEmpty);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await shows(later);
    expect(asked, [2]);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    final stopped = find.byWidgetPredicate((widget) =>
        '${widget.key}'.contains('stopped-') && widget is GestureDetector);
    await settleFrb(tester, until: () => stopped.evaluate().length == 2);
    expect(stopped, findsNWidgets(2));
    await tester.runAsync(p.state.offerConnections);
    expect(asked, [2]);
    expect(started.existsSync(), isFalse);

    await tester.tap(stopped.first);
    await tester.pump(kDoubleTapTimeout);
    await settleFrb(tester, until: started.existsSync);
    expect(started.readAsLinesSync(), ['chair.blend']);

    await p.state.newProject(ask: false, blank: true);
    await openFiles(tester, p.state, path);
    await shows(connect);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await shows(later);
    expect(asked, [2, 1]);
    await tester.tap(find.byKey(const ValueKey('conversion-allow')));
    await settleFrb(tester,
        until: () => started.readAsLinesSync().length == 2);
    expect(started.readAsLinesSync(), ['chair.blend', 'table.blend']);
  }, skip: !engineAvailable || Platform.isWindows);
}
