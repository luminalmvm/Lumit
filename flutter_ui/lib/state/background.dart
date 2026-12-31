// Lumit kept running with no window, so the phones still see this computer.
//
// With Keep running in the background on, closing the window only hides it.
// Lumit sits in the tray (the menu bar on macOS) with Open Lumit and Quit Lumit,
// and opening Lumit again shows the window instead of starting a second one.
// The runner does the hiding, the tray and the handing over
// (windows/runner/flutter_window.cpp, macos/Runner/MainFlutterWindow.swift,
// linux/runner/my_application.cc). This file says what Settings asked for and
// answers the runner.

import 'dart:async';
import 'dart:ui' show AppExitResponse, AppExitType;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../l10n/strings.dart';
import '../shell/window_frame.dart' show heardMacChrome;
import 'window_backdrop.dart';
import 'workspace.dart';

const MethodChannel _channel = MethodChannel('lumit/window');

/// The pointer is on the window's maximise button. On Windows the runner
/// follows the pointer there, not Flutter (lib/shell/window_frame.dart).
final ValueNotifier<bool> maximiseHovered = ValueNotifier<bool>(false);

/// The floating window whose maximise button the pointer is on, by its
/// native handle, or null for none.
final ValueNotifier<int?> floatingMaximiseHovered = ValueNotifier<int?>(null);

/// Told what else the runner says about windows (lib/shell/pop_out.dart).
void Function(String method, Object? arguments)? onWindowEvent;

/// The floating window a runner message names, or null for the main one.
int? _windowNamed(Object? arguments) {
  final window = arguments is Map ? arguments['window'] : null;
  return window is int ? window : null;
}

/// Tell the runner whether closing the window keeps Lumit running, and
/// whether Lumit starts in the tray at sign-in. The runner writes or removes
/// that entry each time, so it follows the copy of Lumit that last started.
/// Never throws, a runner that isn't there is a test.
Future<void> applyBackground(Workspace workspace) async {
  try {
    await _channel.invokeMethod<void>('background', {
      'keep': workspace.keepRunning,
      'signIn': workspace.keepRunning && workspace.openAtSignIn,
      'open': l10n.trayOpen,
      'quit': l10n.trayQuit,
    });
  } catch (_) {
    // No runner listening.
  }
}

/// Bring the window back, for a question that needs one to be asked in.
Future<void> showWindow() async {
  try {
    await _channel.invokeMethod<void>('show');
  } catch (_) {
    // No runner listening.
  }
}

/// Show [title] and [body] as the system's own notification. A click on it
/// brings the window back.
Future<void> notifyDesktop(String title, String body) async {
  try {
    await _channel.invokeMethod<void>('notify', {'title': title, 'body': body});
  } catch (_) {
    // No runner listening.
  }
}

/// Close the window, which with Keep running on leaves Lumit in the tray.
Future<void> closeWindow() async {
  try {
    await _channel.invokeMethod<void>('close');
  } catch (_) {
    // No runner listening.
  }
}

Future<AppExitResponse> answerQuit(
    Future<AppExitResponse> Function() ask) async {
  _quitQuestion(up: true);
  var answer = AppExitResponse.exit;
  try {
    return answer = await ask();
  } finally {
    if (answer == AppExitResponse.exit) {
      await _quitQuestion(up: false);
    } else {
      Timer.run(() => _quitQuestion(up: false));
    }
  }
}

Future<void> listenForQuit() => _quitQuestion(up: false);

Future<void> _quitQuestion({required bool up}) async {
  if (defaultTargetPlatform != TargetPlatform.macOS) return;
  try {
    await _channel.invokeMethod<void>('quitQuestion', up);
  } on MissingPluginException {
    return;
  }
}

/// Answer the runner. [hidden] runs when the window has been closed into the
/// tray. Quit in the tray is an ordinary quit, so the unsaved work question
/// is asked the way closing the window asks it. [reopen] is asked for the
/// open project's path when the graphics driver was reset and the runner is
/// about to start Lumit again.
void listenToRunner(
    {required VoidCallback hidden, required String? Function() reopen}) {
  _channel.setMethodCallHandler((call) async {
    switch (call.method) {
      case 'quit':
        await ServicesBinding.instance
            .exitApplication(AppExitType.cancelable);
      case 'hidden':
        hidden();
      case 'reopen':
        return reopen();
      case 'backdrop':
        WindowBackdrop.refresh();
      case 'chrome':
        heardMacChrome(call.arguments);
      case 'maximiseHover':
        final window = _windowNamed(call.arguments);
        if (window == null) {
          maximiseHovered.value = true;
        } else {
          floatingMaximiseHovered.value = window;
        }
      case 'maximiseLeave':
        final window = _windowNamed(call.arguments);
        if (window == null) {
          maximiseHovered.value = false;
        } else if (floatingMaximiseHovered.value == window) {
          floatingMaximiseHovered.value = null;
        }
      default:
        onWindowEvent?.call(call.method, call.arguments);
    }
  });
}
