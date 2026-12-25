// Opening a web page in the machine's own browser.
//
// In plain terms: Lumit has no browser of its own and is never going to grow
// one. Help ▸ Lumit help hands a web address to the desktop and lets whatever
// the user already reads the web with open it — the same thing the update
// download does when it reveals a file (state/updates.dart), through the same
// per-platform launcher.
//
// **Nothing here goes through a shell.** `Process.start` is given a program and
// a list of arguments, so a URL is one argument whatever punctuation it
// contains; there is no command line for it to be part of. The scheme is
// checked anyway, so a `file:` or a `javascript:` cannot be handed to the
// desktop by a caller that meant a web page.

import 'dart:io' hide Platform;
import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';
import 'package:lumit_flutter/state/win32.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/win32_web.dart';

/// The documentation site, and the page that walks a newcomer through their
/// first composition. Both are real pages on `web-docs/`; the sidebar
/// sections themselves have no index page, so a link must name a page.
const String lumitDocsUrl = 'https://docs.lumitlab.com/';

/// An effect's page in the manual, or null when it has none: a plug-in's or an
/// extension's. Lumit's own have a page each, named after their label, in a
/// folder for their category.
String? effectManualUrl({
  required String name,
  required String category,
  required String label,
  required String namespace,
}) {
  if (namespace != 'builtin') return null;
  final folder = switch (category) {
    'blur_sharpen' => 'blur-sharpen',
    // Fractal noise, the one built-in texture, kept its page when the
    // Textures family was split out of Generate.
    'textures' => 'generate',
    'siceliot_drivers' => 'siceliot',
    // The one category that fills two folders.
    'controls' => const {
      'slider_control',
      'angle_control',
      'checkbox_control',
      'colour_control',
      'point_control',
      'custom_controls',
    }.contains(name)
        ? 'controls'
        : 'drivers',
    _ => category,
  };
  final page = label
      .toLowerCase()
      .replaceAll(RegExp(r'[^a-z0-9]+'), '-')
      .replaceAll(RegExp(r'^-|-$'), '');
  return '${lumitDocsUrl}effects/$folder/$page/';
}
const String lumitGuidesUrl =
    'https://docs.lumitlab.com/start/first-composition/';

/// What shipped in each version — the welcome screen's *What's new*. It is on
/// the main site rather than the documentation one, because the release notes
/// are `web/src/pages/releases/`, not a docs page.
const String lumitReleasesUrl = 'https://lumitlab.com/releases/';

const String lumitPrivacyUrl = 'https://lumitlab.com/privacy/';
const String lumitTermsUrl = 'https://lumitlab.com/terms/';
const String lumitSupportMail = 'mailto:hello@lumitlab.com';

const String webView2Url =
    'https://developer.microsoft.com/microsoft-edge/webview2/#download';

/// How Lumit opens a web page, and the seam a test replaces.
///
/// A top-level function rather than a parameter threaded through every caller:
/// this is the desktop, not a collaborator, and every caller wants the same
/// one. A suite that must not launch a browser swaps it and puts it back.
Future<bool> Function(String url) openExternalLink = launchInDefaultBrowser;

/// Hand [url] to the desktop. Answers whether the launcher started, not
/// whether a page ever appeared — that is the browser's business and there is
/// nothing to wait for.
///
/// Never throws: a machine with no browser registered, or no `xdg-open`, has
/// not done anything wrong, and an editor that fell over because a help link
/// could not be followed would be absurd. The caller says so in the status
/// line instead.
Future<bool> launchInDefaultBrowser(String url) async {
  if (!_isWebAddress(url) && url != lumitSupportMail) return false;
  if (kIsWeb) return openInTab(url);
  return _openWithSystem(url);
}

bool canOpenExport(String path) => !kIsWeb && File(path).isAbsolute &&
    RegExp(r'\.(mp4|mov|mkv|avi|webm|wav|m4a|gif|webp|mxf)$',caseSensitive:false).hasMatch(path);

Future<bool> openExportFile(String path) async {
  if (!canOpenExport(path)) return false;
  final file = File(path);
  if (!await file.exists()) return false;
  return _openWithSystem(file.path);
}

Future<bool> _openWithSystem(String url) async {
  try {
    switch (Platform.operatingSystem) {
      case 'windows':
        // What Windows itself uses to follow a link, and the one launcher that
        // opens no console window on the way — `cmd /c start` flashes one.
        await Process.start(
          'rundll32',
          ['url.dll,FileProtocolHandler', url],
          mode: ProcessStartMode.detached,
        );
      case 'macos':
        await Process.start('open', [url], mode: ProcessStartMode.detached);
      default:
        await Process.start('xdg-open', [url], mode: ProcessStartMode.detached);
    }
    return true;
  } catch (_) {
    return false;
  }
}

bool _isWebAddress(String url) {
  final parsed = Uri.tryParse(url);
  return parsed != null &&
      (parsed.scheme == 'https' || parsed.scheme == 'http') &&
      parsed.host.isNotEmpty;
}
