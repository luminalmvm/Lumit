import 'dart:io';

const _plugin = '/Library/OFX/Plugins/LumitPreview.ofx.bundle';

bool resolveLinkInstalled() => Directory(_plugin).existsSync();

Future<bool> setResolveLink(bool on) async {
  final home = Platform.environment['HOME'];
  if (home == null) return false;
  final app = File(Platform.resolvedExecutable).parent.parent.parent.path;
  final copy = on
      ? ' & " && ditto " & quoted form of (item 2 of argv) & " " & quoted form of (item 1 of argv)'
      : '';
  try {
    final result = await Process.run('/usr/bin/osascript', [
      '-e',
      'on run argv',
      '-e',
      'do shell script "rm -rf " & quoted form of (item 1 of argv)$copy '
          'with administrator privileges',
      '-e',
      'end run',
      _plugin,
      '$app/Contents/Resources/Resolve/LumitPreview.ofx.bundle',
    ]);
    if (result.exitCode != 0) return false;
    final menu = File('$home/Library/Application Support/Blackmagic Design/'
        'DaVinci Resolve/Fusion/Scripts/Utility/Create Lumit Composition.lua');
    if (on) {
      await menu.parent.create(recursive: true);
      final root = app.replaceAll(r'\', r'\\').replaceAll('"', r'\"');
      await menu.writeAsString('local root = "$root"\n'
          "assert(loadfile(root .. '/Contents/Resources/Resolve/link.lua'))(root)\n");
    } else if (await menu.exists()) {
      await menu.delete();
    }
    return true;
  } on Exception {
    return false;
  }
}
