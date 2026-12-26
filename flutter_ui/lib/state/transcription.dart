// Hearing speech in the open project: the transcription that is running, and
// starting one.
//
// # In plain terms
//
// One transcription runs at a time, on the engine's own thread. Every panel
// that shows its progress reads [TranscriptionState.progress], fed by one
// listener on the project, so a job started anywhere (the Captions panel, Cut's
// transcript, the Project panel) shows everywhere and finishes everywhere.
//
// Starting one asks for the speech model first when it is not installed. The
// asking is a dialog, so the caller hands it in: `shell/speech_install_dialog_frb.dart`
// has `transcribeWithPrompt`, which is what a panel calls.

import 'dart:async';

import 'package:flutter/foundation.dart';

import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';

String _footageItemName(ProjectReference? project, String id) {
  String? walk(List<ItemReference> items) {
    for (final item in items) {
      switch (item) {
        case ItemReference_Footage(:final field0)
            when field0.internalid.toString() == id:
          return item.name();
        case ItemReference_Folder(:final field0):
          final found = walk(field0.getChildren());
          if (found != null) return found;
        case _:
          break;
      }
    }
    return null;
  }

  try {
    return walk(project?.getItems() ?? const []) ?? '';
  } catch (_) {
    return '';
  }
}

class TranscriptionState extends ChangeNotifier {
  TranscriptionState() {
    progress.addListener(_activityChanged);
  }

  Timer? _timer;
  BridgeSpeechActivity? _model;
  BridgeSpeechActivity? get model => _model;
  bool _cancelling = false;
  bool get cancelling => _cancelling;

  String? _item;
  String _file = '';
  String get file => _file;

  void _activityChanged() {
    final id = progress.value?.item;
    if (_item != id) {
      _item = id;
      _file = id == null ? '' : _footageItemName(_project, id);
    }
    if (!running) {
      _timer?.cancel();
      _timer = null;
      _cancelling = false;
      _model = null;
    } else if (_timer == null) {
      _model = _currentModel();
      _timer = Timer.periodic(const Duration(milliseconds: 200), (_) {
        final next = _currentModel();
        if (next != _model) {
          _model = next;
          notifyListeners();
        }
      });
    }
    notifyListeners();
  }

  BridgeSpeechActivity? _currentModel() {
    final current = speechActivity();
    return current != null && !current.idle ? current : null;
  }

  final ValueNotifier<BridgeTranscribeEvent?> progress = ValueNotifier(null);

  StreamSubscription<BridgeTranscribeEvent>? _watch;
  ProjectReference? _project;

  void adopt(ProjectReference project) {
    unawaited(_watch?.cancel());
    _project = project;
    progress.value = project.transcriptionProgress();
    _watch = project.watchTranscription().listen(_heard, onError: (_) {});
  }

  void _heard(BridgeTranscribeEvent event) {
    final over = event.stage == BridgeTranscribeStage.cancelled ||
        (event.fraction >= 1 &&
            (event.stage == BridgeTranscribeStage.done ||
                event.stage == BridgeTranscribeStage.failed));
    progress.value = over ? null : event;
  }

  bool get running => progress.value != null;

  /// Hear `items`, after [install] has put the speech model in place if it is
  /// missing. Null when nothing ran: a job already running, the install
  /// turned down, or the engine refusing.
  Future<BridgeTranscribeOutcome?> start(
    List<FootageReference> items,
    BridgeTranscribeOptions options, {
    required Future<BridgeTranscribeOptions?> Function() install,
  }) async {
    final project = _project;
    if (project == null || running || items.isEmpty) return null;
    final ready = speechReady();
    final installed = ready.runtime &&
        (options.speakers == 1 || ready.speakers) &&
        speechPackFor(
              language: options.language,
              model: options.model,
              aligner: options.aligner ?? '',
              translate: options.translate,
            ) !=
            null;
    if (!installed) {
      final fitted = await install();
      if (fitted == null) return null;
      options = fitted;
    }
    if (running || !identical(project, _project)) return null;
    try {
      return await project.transcribe(items: items, options: options);
    } catch (_) {
      return BridgeTranscribeOutcome(
        done: 0,
        failed: items.length,
        cancelled: false,
      );
    } finally {
      if (identical(project, _project)) progress.value = null;
    }
  }

  /// Stop the running transcription. What has finished stays.
  void cancel() {
    if (!running || _cancelling) return;
    _project?.cancelTranscription();
    _cancelling = true;
    notifyListeners();
  }

  @override
  void dispose() {
    _timer?.cancel();
    unawaited(_watch?.cancel());
    progress.dispose();
    super.dispose();
  }
}
