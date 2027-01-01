import 'dart:io';

import 'package:flutter/foundation.dart' show kIsWeb;

final _folder = File(Platform.resolvedExecutable).parent;
final _app = Platform.isMacOS ? _folder.parent.parent.path : _folder.path;
final _resources = Platform.isMacOS
    ? '$_app/Contents/Resources/Resolve'
    : '$_app${Platform.pathSeparator}Resolve';
const _macPlugin = '/Library/OFX/Plugins/LumitPreview.ofx.bundle';

File? get _menu {
  final env = Platform.environment;
  final scripts = Platform.isMacOS
      ? '${env['HOME']}/Library/Application Support/Blackmagic Design/'
          'DaVinci Resolve/Fusion/Scripts'
      : '${env['APPDATA']}/Blackmagic Design/DaVinci Resolve/Support/'
          'Fusion/Scripts';
  if (env[Platform.isMacOS ? 'HOME' : 'APPDATA'] == null) return null;
  return File('$scripts/Utility/Create Lumit Composition.lua');
}

final Future<bool> resolveLinkAvailable = kIsWeb
    ? Future.value(false)
    : Directory('$_resources/LumitPreview.ofx.bundle').exists();

Future<bool> resolveLinkInstalled() => _menu?.exists() ?? Future.value(false);

Future<ProcessResult> _macPluginCopy(bool on) {
  final copy = on
      ? ' & " && ditto " & quoted form of (item 2 of argv) & " " & quoted form of (item 1 of argv)'
      : '';
  return Process.run('/usr/bin/osascript', [
    '-e',
    'on run argv',
    '-e',
    'do shell script "rm -rf " & quoted form of (item 1 of argv)$copy '
        'with administrator privileges',
    '-e',
    'end run',
    _macPlugin,
    '$_resources/LumitPreview.ofx.bundle',
  ]);
}

Future<ProcessResult> _windowsPluginPath(bool on) => Process.run(
      'powershell.exe',
      [
        '-NoProfile',
        '-NonInteractive',
        '-Command',
        r'''$own = $env:LUMIT_RESOLVE
$paths = @([Environment]::GetEnvironmentVariable('OFX_PLUGIN_PATH', 'User') -split ';' |
    Where-Object { $_ -and $_.TrimEnd('\', '/') -ine $own })
if ($env:LUMIT_LINK) { $paths += $own }
[Environment]::SetEnvironmentVariable('OFX_PLUGIN_PATH', $(if ($paths) { $paths -join ';' }), 'User')''',
      ],
      environment: {'LUMIT_RESOLVE': _resources, 'LUMIT_LINK': on ? '1' : ''},
    );

Future<bool> setResolveLink(bool on) async {
  final menu = _menu;
  if (menu == null) return false;
  try {
    final result = Platform.isMacOS
        ? await _macPluginCopy(on)
        : await _windowsPluginPath(on);
    if (result.exitCode != 0) return false;
    if (on) {
      await menu.parent.create(recursive: true);
      final root = _app.replaceAll(r'\', r'\\').replaceAll('"', r'\"');
      final link = Platform.isMacOS
          ? '/Contents/Resources/Resolve/link.lua'
          : '/Resolve/link.lua';
      await menu.writeAsString('local root = "$root"\n'
          "assert(loadfile(root .. '$link'))(root)\n");
    } else if (await menu.exists()) {
      await menu.delete();
    }
    return true;
  } on Exception {
    return false;
  }
}
