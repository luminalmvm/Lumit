# Transcription and subtitles in Lumit

Transcribe a recording once. Use its words to edit the composition, correct mistakes and create subtitles. An editor can change the cut, the wording or the look in any order.

## 1. Transcribe

- Start from footage, a selection or the current edit. Use the same **Transcribe** action from Project, Transcript and Captions. **Create captions** should use existing words and offer to transcribe only missing material.
- Choose the sound and range, with automatic language detection and optional speaker identification. Allow a language correction for one passage. Preserve hesitations, repeats and false starts so the editor can decide what to keep.
- Show completed passages as they arrive. Let the editor start working, cancel and resume. Preserve previous work when changing microphones or retrying one passage. Transcribe again starts from zero and replaces the chosen stream only after a successful pass. Keep the prior transcript available for undo.
- Keep analysis local. **Settings → Addons** manages downloads and the preferred Cohere size (Automatic, Full or Nano). A change affects future analysis. Previously edited projects open, play and export without model downloads.

### Local recognition

Full uses Q4. Nano 1.1 uses INT8 for the quantized matrix weights. The manifest selects the encoder, decoder and matching data files together. Earlier packs without a precision field use Q4.

The [add-on catalogue](https://github.com/luminalmvm/lumit-addons) owns the manifests, pinned downloads and Nano conversion tool. Desktop packages contain neither the model files nor the model runtime. The speech installer and Settings use the same catalogue and installed packs. An offline install uses the pack’s `addon.json` and its verified files.

| Spoken language | Recognition and timing | Long recordings |
| --- | --- | --- |
| The 14 Cohere languages | Cohere Transcribe 2.0 or Nano with its own timestamp and word boundary heads | Up to 35 seconds. Split at the lowest energy in the last five seconds. |
| Russian | GigaAM v4 with token frame times | GigaAM voice detection, padding and pause grouping, with a 30 second limit. |
| Other supported European languages | Orukeet with its own Parakeet TDT decoder and token durations | Full attention within 30 seconds. Silero chooses the split point. Both sides go to the recogniser without removing any samples. |

**Detect** can check for Russian before Cohere when GigaAM is installed. Choose the spoken language for Orukeet. Whisper continues to cover translation and other languages. The recogniser gives source-relative times to the same editing and caption system. Re-aligning a correction is a separate operation.

Each worker keeps a moving audio buffer. If Cohere reaches the token limit without finishing, retry that passage on either side of a quiet point near the middle. Stop with an error if a passage under eight seconds still exhausts the decoder. GigaAM uses ten-second detection windows on the original sample grid. For uninterrupted speech, commit the first split once a minute of context is available. The split can differ from analysing an entire file at once. Checkpoints include only completed passages.

The editor processes the entire selection one stage at a time. When needed, the Russian detection pass runs first. Recognition finishes for all sources before a separate word aligner starts. Between passes, keep sample ranges and draft words and read the original audio again. Publish a passage only once its word timings are ready. A single-pass stream that cannot be read again uses bounded batches instead.

One speech session at a time can hold a recogniser or a word aligner. Reserve the pack size and estimated working memory against the process budget before loading. Release the recogniser before alignment. The worker can keep one loaded word aligner and its reservation for corrections. Release both together when another model is needed, the project closes, a job is cancelled, the installed packs or device preference change, export starts, memory runs low or the aligner has been idle for 30 minutes. The status bar shows the reservation, which can differ from actual device usage, and lets the editor unload the idle aligner.

All model packs share the installed ONNX Runtime and one device selector. Choose a provider when opening a model. Keep paired graphs together and keep Cohere's intermediate tensors on the device. Orukeet and Whisper accelerate the encoder and run their recurrent decoders on the CPU. Speech detection and speaker analysis also run on the CPU.

| Model | Automatic preference among installed providers |
| --- | --- |
| Cohere Full and Nano | CUDA, Vulkan via WebGPU, Core ML, DirectML, CPU |
| GigaAM v4 | CUDA, Vulkan via WebGPU, Core ML, CPU |
| Orukeet and Whisper | DirectML, Core ML, CUDA, Vulkan via WebGPU, CPU |

The Windows catalogue runtime includes DirectML and WebGPU. Linux includes WebGPU and Apple silicon uses Core ML. All desktop platforms use ONNX Runtime 1.24.4 (API 24). The optional CUDA provider uses the same release. Lumit installs the extra libraries beside the existing runtime only on explicit request. A device preference reorders compatible choices for new sessions. The browser build needs a separate ONNX Runtime Web integration. GigaAM's current graph opens on DirectML but fails at inference on a reshape. Do not retry a different provider halfway through a transcript. Cache a result only when the providers used match the key for both the main pack and any Russian pass.

For comparisons, `LUMIT_SPEECH_DEVICE` accepts `auto`, `cpu`, `directml`, `coreml`, `cuda` or `vulkan`. An explicit provider must initialise successfully. ONNX Runtime can still run individual operations on CPU. Compare completed transcripts, word times and provider profiles as well as model load and warm pass times.

**Ready when** a long recording stays responsive, timings remain stable across pauses and analysis windows, and retrying one passage replaces its corrections and manual timings while leaving all other words intact.

## 2. Edit the composition through words

Use the existing **Transcript** panel. In Source, find and audition a passage, then insert, overwrite or append it. In Composition, read what plays. Clicking a word seeks. Selecting speech shows the matching range on the timeline and waveform.

- Use the timeline's existing commands to lift, ripple delete, cut, copy, paste, move and restore. Respect locked layers, linked picture and sound, and ripple exclusions. Undo each operation in one step.
- Keep the spoken interval separate from the splice. Preview the actual join with surrounding audio. Protect neighbouring syllables, breaths and other voices. Offer review when there is no clean cut.
- Review pauses, fillers and repetitions in context, exclude individual matches and apply the accepted edits together. Keep uncertain speech out of automatic removal.

**Ready when** two uses of the same words can be edited independently, and an edit made on the timeline produces the same transcript and captions as the equivalent edit made through words.

## 3. Correct text and find or replace

| Intent | Where | Effect |
|---|---|---|
| Correct what was said | Edit text in Transcript | Correct the source once. Update all linked uses. Preserve intentional caption rewrites. |
| Change what the audience reads | Edit text in Captions | Change only the selected captions on that layer. Leave the transcript and media alone. |
| Remove recorded speech | Select words in the composition transcript and run an editing command | Edit the selected occurrences and their linked media. |

Keep the current panels and share matching rules. Support next, previous, match case, whole words, Replace and Replace All. Default to the current view, with a selection limit when needed. Make the target visible. Each result identifies the exact match, including repeated matches within one caption.

Before a batch replacement, show how many distinct source corrections affect how many uses, or how many caption matches will change. Skip ambiguous matches across cuts and explain what was skipped. Preview and commit use the same matches. One undo restores text, timing and links. Replacing with empty text never cuts media.

Cache the 16 kHz mono sound for corrections as independently readable 16-bit blocks in the timeline media cache. The recording, audio stream and sample position identify a block. Skip missing or invalid blocks and read the original media when needed. Keep the original floating-point input for transcription. A correction batch shares one editable snapshot per source and keeps the changed ranges in undo history.

Keep timing for equivalent spelling, case and punctuation. If the spoken words change, measure just that phrase between trusted neighbours. Preserve manually set boundaries. A correction can request only an alignment pack. Use the original aligner or, for transcripts with native times, a compatible installed aligner. Report progress through the same speech job as transcription. Commit a replacement batch together after the final cancellation and revision checks. If the words cannot be matched, keep the existing edges for one-to-one replacements or divide the original interval evenly and flag the estimate for review. Let the editor audition and adjust word edges on the waveform.

**Ready when** a repeated name can be corrected throughout a recording, shortened in one caption and undone independently, with no change to the cut or surrounding word times.

## 4. Create and revise subtitles

Use one editable **Caption layer** from plain text through custom animation. Start with a transcript, imported subtitles or manually typed captions. Preview changes in the Viewer.

| Decision | Editor controls | What stays intact |
|---|---|---|
| Which words appear together | Reading speed, pauses, speaker changes, lines, words per caption and manual splits or joins | Source word timings |
| When a caption appears | Drag its edges, set gaps and adjust reading time | Spoken timing and the media edit |
| How it looks | Text and Paragraph controls, emphasis, position and saved styles | Text, grouping and custom timing |
| How it moves | Spoken-word Text animators, easing and offsets | Hand edits and the link to the sound |

Offer familiar starting looks such as plain subtitles, a box, active-word highlights, karaoke, progressive reveals and one word at a time. Let an editor start with a preset, customise its normal Text animators and save the result. A preset that changes grouping should make that change explicit. Preserve manual line breaks, timing, emphasis and positioning when regrouping. Preview conflicts before replacing manual work.

Duplicate a caption layer for a different treatment. Both follow the same speech. Each keeps its own wording overrides, layout and animation. If a cue has only a display interval, allow plain subtitles immediately. Offer alignment to matching speech or manual word timing for precise highlights. Keep authored timing on substantially rewritten text separate from measured speech.

Export plain subtitles through the existing file formats and animated captions with the picture. Show which styling and timing the chosen output retains.

**Ready when** the editor can make both plain and animated subtitles from one analysis, change the cut, correct a phrase, restyle one layer and reopen the project with both results intact.

## Shared engineering rules

1. Keep measured words with the recording, stream and channels. Resolve each use through the existing timeline timing rules. Save captions as editable presentation with links and local overrides. Use stable word references where edits need them.
2. Share one mapping across Transcript, Captions, Viewer and export. Verify trims, slips, repeated uses, independent audio moves, nesting and Retime. Preserve existing projects and manually authored cues.
3. Keep the existing speech worker. Reuse recognition and alignment work. Ignore late results after undo or a newer correction. Playback, styling, ordinary timeline changes and export never trigger speech analysis.
4. Validate English, Russian and mixed speech before selecting defaults. Compare full and Nano on identical recordings. Check native word boundaries on Russian and the languages routed to Orukeet. Compare CPU and GPU using the same model files. Measure start and end errors, rejected words, audible damage, correction latency and playback impact.

**First demonstration.** Transcribe, place a passage twice, correct it once, remove one occurrence and undo. Create plain and animated captions. Change the grouping and retime the passage. Verify both outputs after reopening. This exercises all four workflows before expanding the model catalogue or building additional tools.
