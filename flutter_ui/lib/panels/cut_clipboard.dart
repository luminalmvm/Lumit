import 'package:lumit_flutter/main.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../src/rust/api.dart' show BridgeError;
import '../src/rust/api/composition.dart';
import '../src/rust/api/cut.dart';
import 'paste_attributes.dart';

Object? cutClipsCopiedIn;

bool cutClipsHeld(Object? project) =>
    project != null && identical(project, cutClipsCopiedIn);

bool copyTimelineClips(LumitState app, LumitUiState ui,
    CompositionReference comp, List<UuidValue> clips,
    {required bool linked}) {
  BridgeCutResult result;
  try {
    result = comp.cutCopy(clips: clips, linked: linked);
  } on BridgeError {
    result = BridgeCutResult.nothing;
  }
  ui.reportCut(result);
  if (result != BridgeCutResult.done) return false;
  captureAttributes(ui, clips: clips);
  cutClipsCopiedIn = app.project;
  return true;
}
