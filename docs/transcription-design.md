# Speech, editing and captions in Lumit

**Implementation roadmap · model choices pending validation**

**Measure speech once on the recording.** Every use of that recording in a composition shares the words and their measured times. The edit decides where they play. A caption decides what the audience reads. This follows [editing across workspaces](cut-editing-design.md).

| Decision | Consequence |
|---|---|
| One **Transcribe** action | Choose sound, range and language. Every workspace uses the same transcript, progress and undo history. |
| One model preference per device | **Automatic** by default, with **Cohere Transcribe 2.0** and **Cohere Transcribe 2.0 Nano** as explicit choices. Changing it leaves saved work untouched. |
| Cohere first where it supports the language | Share its audio analysis between recognition and timing. Test GigaAM v4 for Russian and mixed Russian/English speech. |
| Word timing has to earn trust | Check where each word starts and ends, then listen to the actual splice. A plausible timestamp alone cannot authorise an automatic cut. |

**First milestone.** Compare real dialogue edits before changing the project format. Start with the [candidate models](#6-speech-models), [delivery order](#9-implementation-order-and-exit-conditions) and [acceptance tests](#10-how-we-choose-the-defaults).

## 1. The edit we should be able to make

1. Import a long recording with game sound, a host microphone and a guest call. Audition the sources, choose the two voices and name the host microphone once. Transcribe the selected region first. Start reading while the rest runs in the background.
2. Search for “watch the fight”. Audition three takes on the source waveform and append the second one. Reuse it for a cold open. Select a word to see its waveform and corresponding clips. Click to seek and press Space to listen.
3. Correct “team ups” to “teamups”. Both uses update. Only the changed phrase gets measured again. Change the opening caption to “WATCH THIS”. The interview transcript and the other caption keep their wording.
4. Remove a false start. Audition the join with context. Hear the guest speaking over it. Keep the guest, shorten the host pause, preserve the picture cut and leave the music running. Undo in one step.
5. Split a caption before “fight”, adjust a line break and bring its entrance forward. Highlight “fight” as spoken. Use that occurrence to start a title animation and a glow two frames later.
6. Slip the take in a nested composition, add a speed ramp and move dialogue earlier in Audio. Check the caption, highlight and glow against the sound. Open the project on a device with Nano, then one with no models installed. Both must play and export the saved result unchanged.

## 2. Editor controls

### Transcribe

Use one compact sheet from Project, a source, an audio selection, Transcript or Captions. Remember intentional choices where they still apply. Verify stream and channel identity on a different file.

| Control | Default and behaviour |
|---|---|
| Audio source | Selected footage or audible selection. Audition and choose streams or channels when needed. Prefer isolated voices. |
| Range | Current selection or region, otherwise the recording. Offer to continue through the rest. |
| Language | **Detect automatically**. Allow an explicit language and a correction for a single passage. |
| Identify speakers | Off. Preserve named microphones even when off. |
| Custom vocabulary | Optional names and specialist terms. Use only supported hints. Never insert an unheard word to satisfy a hint. |

Preserve fillers, repetitions and false starts. Hiding them in captions leaves the original words and sound intact.

### Settings → Transcription

**Speech model** is the only model selector. It applies to future analysis on this device. Keep it out of the project and synced profile. Show the effective choice, download size, installation state and space used. Reuse Addons for installing and removing packs. Request a download only when needed and show its size before proceeding.

| Choice | Policy |
|---|---|
| **Automatic** | Choose once when a job starts using qualified results for the device and available memory. Prefer the full model where it meets editing budgets. Prefer Nano on constrained devices, including future mobile targets once measured. |
| **Cohere Transcribe 2.0** | Request the full model for Cohere recognition. If unavailable, offer installation or a deliberate change of preference. |
| **Cohere Transcribe 2.0 Nano** | Request the smaller model for Cohere recognition on any supported device. Apply the same installation rules as the full model. |

Language support takes precedence. Selecting the full model never forces Russian through an unsupported recogniser. Show required language support before starting. Lumit chooses alignment, speaker models, precision and execution device automatically. Record actual versions and execution details for diagnostics. Never silently substitute a different explicit choice or send audio to a service.

To revisit accepted words, explicitly transcribe again or **Realign existing text**. Compare the affected passage before replacing edits. A transcript remains usable after removing a pack.

## 3. What an edit means

| Editor action | What changes | Audio work |
|---|---|---|
| Fix capitalisation, punctuation, spelling of an equivalent spoken form, or line wrapping | Display text and layout. Keep the mapping to the same spoken words. | None when equivalence is known |
| Correct what was said | Source transcript, reflected in every use. Show the affected uses before a batch edit. | Realign only the changed phrase if the spoken units changed |
| Rewrite a caption for brevity, censorship or translation | The selected caption version. Keep its references to the original passage. | None. The new text has no measured word times unless it matches the recording |
| Split, join or move a word between captions | Caption grouping and presentation boundaries | None |
| Drag a word edge on the source waveform | An explicit source timing correction. Pin it until released. | None |
| Drag a caption edge | When that caption is visible in this edit | None. The spoken word stays where it was heard |
| Delete, lift, move or copy selected speech in the composition | The selected occurrences through Lumit's ordinary editing commands | Read existing timing and edit boundaries |
| Type a replacement into a text field | Text only. Deleting the entire field does not delete media. | Depends on whether the text is a correction or a caption rewrite |
| Change the speaker, style or line density | Speaker assignment or presentation | No new recognition or word measurement |

**The safe default depends on where you type.** Editing a transcript corrects the words associated with the recording. Editing a caption changes that caption. Offer **Correct transcript** from the caption menu and **Edit caption** from the transcript. A source view never cuts the recording. In the composition view, Delete with a word selection uses the existing editing command. Inside a text field it edits characters. During playback, follow the current word until the editor scrolls, selects or types.

### Across workspaces

- **Transcript** shows Source or Composition with the same word selection. Search across a folder in Source. Composition follows the current edit. Keep selection, scroll and playhead when switching pages. Show a small status only where a passage is pending or uncertain. Use the existing waveform for precise work.
- **Captions** shows the currently selected language and version. Keep direct word operations, manual breaks, reading speed, speaker labels, punctuation, emphasis and style. Show proposed reflow on the affected passage before overwriting manual grouping. Keep the same Text controls in Cut and compositing.
- **Audio** exposes the same selection on the waveform with spoken boundaries, room to drag, a short loop and a way to audition the proposed join. The graph and Inspector can reference a word without making another copy of its text.
- Reuse existing panels, shortcuts, transcript search, timeline regions, waveform tiles, snapping and playback. Show the result in Studio and Lantern at narrow widths. No second transport, new workspace or permanent row of model controls.

## 4. Data and timing

| Owner | Stores | Example |
|---|---|---|
| Recording | Stable footage ID, audio stream and channel selection, source sample clock, media revision and analysis coverage | Host mic, left channel |
| Source transcript | Stable passage and word IDs, measured source spans where known, original and corrected text, language, speaker, provenance and revisions | The word “fight” belongs to this recording |
| Occurrence in the edit | A reference through the composition, nesting path, clip or layer placement, active angle and time mapping | The second use of “fight” after the speed ramp |
| Caption version | References to words or passages, grouping, displayed text, optional local overrides, language, emphasis, layout and entrance/exit offsets | A short English caption for the cold open |
| Animation or edit reference | Target occurrence, word or passage, start or end, offset and attachment policy | Start the glow two frames after this occurrence begins |

Persist source-relative time using Lumit's rational time types. Map decoded samples through stream timestamps, source offsets and resampling exactly once. Record model resolution separately. Keep the uncertainty of a boundary even when storing it at sample resolution. Convert to picture frames only for an action that needs picture frames. Sound-only trims keep their sample positions.

**Identity survives editing.** Use stable document IDs for all references. A word reused twice has one source ID and two occurrences. A split preserves the surviving occurrence or creates explicit children with lineage. Copying produces a distinct placement. When “team ups” becomes “teamups”, retain a mapping from both old words to the new span. A reference to the old first onset or last end can follow. An ambiguous reference to the deleted internal boundary needs review. Undo restores the original IDs and bindings.

**One mapping for every reader.** Rust resolves a word through the audible source, trim, slip, speed, nested composition, multicam angle and placement to zero, one or several intervals. Use the same result for highlighting, captions, snapping, searching, selecting, text animations and export. Compute it once per affected range and revision. Cache projected intervals separately from source analysis.

- A split through a word shows only its surviving sound. Coalesce adjacent continuous pieces for reading. Flag partial words at cuts.
- A forward ramp maps the start and end separately. A hold creates no repeated speech. A reversed section remains inspectable in Source and has a visible reverse interval in the composition. Do not offer forward dialogue cuts on backwards sound. A repeated forward run can yield another occurrence.
- Follow the audible placement across unlinking, J/L cuts and independent audio moves. A muted layer remains available to inspect. The composition's audible view respects mute, solo and angle selection. Auditioning a sidechain never rewrites the transcript.
- A source transcript follows the original recording through gain, EQ and ordinary processing. Existing audio latency compensation determines where that sound is heard. For a delay, a processed voice or a bus with no unique source mapping, offer explicit analysis of a versioned mix. A mix result supports review and captions. Require a known source before cutting dialogue.
- When a target disappears, hide its dependent occurrence for that interval and expose a broken reference for repair. Never retarget by searching for the same spelling elsewhere. Let the editor deliberately detach a caption or bake an animation into ordinary editable keys.

## 5. When a word is ready to edit

Recognition answers **what might have been said**. Forced alignment takes the proposed words and a piece of audio and estimates **where those words were spoken**. An aligner can assign times even to a bad sentence. A successful model call alone is insufficient evidence for a cut.

| What the editor sees | What Lumit knows | Available actions |
|---|---|---|
| Draft | Text and a rough passage interval | Read, search, correct, audition the passage and export text |
| Timing | A new correction is being measured | Keep editing. Unaffected words remain usable |
| Ready | Validated audio alignment, or an explicitly confirmed manual span | Highlights, snapping, animation and a candidate cut subject to the join check below |
| Review | Weak match, overlap, missing audio, unsupported language or an ambiguous replacement | Listen, retry the phrase, set edges manually or keep it as display text |

A detached caption keeps its own editable interval. Store timing origin separately from status. Distinguish machine alignment, manually set edges, legacy estimates and imported timings. Keep recognition confidence separate from alignment quality. A score of zero is never a substitute for missing data.

### A correction from keystroke to commit

1. Commit the text immediately. Compare spoken units, preserving original Unicode, punctuation, casing and the mapping from visible characters to spoken units. Handle contractions, numbers, acronyms, mixed languages, right-to-left writing and languages without spaces. “$20” may map to two spoken words. A changed token count alone cannot decide equivalence.
2. Keep unchanged word IDs and times. If pronunciation or word boundaries changed, invalidate only the affected timing and dependent uses. Wait for the text commit before starting model work, including when the editor uses an input method that composes several keystrokes into one character.
3. Use the nearest trusted words and manual pins as boundaries. Start with the AutoSubs limit of up to one second of extra audio on each side, bounded by the recording and neighbouring words. Use cached acoustic scores when valid. If there is no space or a phrase crosses a discontinuity, offer a wider passage for review.
4. Check language support, token coverage, matching evidence, order, finite positive duration and bounds. Compare to the surrounding speech and silence. Flag weak matches, skipped speech, conflicting text or overlap for review. Never divide the interval by character or word count. Keep uncertain audio out of bulk removal.
5. Apply only if the target source revision, text, channel, timing anchors and job token still match. If a neighbour changed, recompute the window. An intervening trim changes the occurrence mapping only. Undo or relink discards stale work. One correction is one undo step, including its derived timing, even if later edits have landed. Redo uses the measured result when still valid.
6. Preserve unresolved corrections through save and recovery. Export plain text freely. Static captions and subtitle files need valid cue intervals. For a requested word animation with missing timing, identify the affected cues and offer review or an explicit static version. Unrelated exports remain available.

### A cut is a different decision

Keep the aligned speech span, the suggested media cut and the caption's display interval independent. For a cut, look for a quiet join between words, preserve breaths and consonants, give the editor handles and audition the splice. Use a short anti-click fade where appropriate. Show both sides of any overlap, protected layers, linked picture and ripple recipients before applying a bulk edit. A selection that would lose someone else's words needs a decision. If no safe join exists, require review. Invalidate the preview when the selection, timing or edit changes.

For **shorten pauses**, set the amount of silence to leave and respect speaker changes. For **remove fillers**, separate actual words, repetitions and uncertain sounds. Audition, exclude individual suggestions and commit accepted changes as one transaction. Reuse the [existing editing commands](../crates/lumit-bridge/src/api/cut/transcript/edits.rs) for preview, commit, undo and restoration.

## 6. Speech models

**Recognition** proposes words. **Alignment** locates supplied words in recorded sound and can refine their edges. **Editing** chooses safe joins using the actual composition. Recognition and alignment can share a single pass. Corrections can request alignment alone.

Keep the existing speech worker. Give it two operations, **transcribe audio** and **align supplied text**. Both return passages in source time with words, available timing evidence and unresolved spans. Keep model tensors inside the analysis worker. The project stores accepted results. Timeline commands use the same words regardless of which model produced them.

### Choosing a language

Use the [model manifest](../crates/lumit-ml/src/manifest.rs) to record which languages and operations each installed pack can perform. Keep selection in Rust. An explicit language wins. Automatic detection must distinguish Russian, supported Cohere languages and uncertain speech. Cohere's own language choices exclude Russian, so relying on that choice alone would miss the Russian path. Test detection on representative voiced passages, including a language change well into a recording. If uncertain, let the editor correct the passage without rerunning the whole file.

| Speech | First choice to test | Evidence needed |
|---|---|---|
| Cohere's 14 languages | Selected Cohere variant for transcription and refined alignment | Qualify by language and writing system. Begin with English. |
| Russian | GigaAM v4 for text and initial positions, then test Cohere Nano for finer edges | Compare actual word errors and joins with GigaAM alone and an independent Russian aligner. |
| Russian mixed with English | Test GigaAM v4 on the whole bilingual passage | Check rapid switches, borrowed terms, names and game callouts. Avoid switching models on every foreign word. |
| Other languages | Retain installed Whisper support where useful | Offer the operations that pass validation. With passage timing alone, allow reading, search, manual timing and cue editing. |

Show unavailable capabilities before analysis. Keep unsupported or ambiguous passages for review. Add another model only when it solves a demonstrated gap. There is no user-facing catalogue of recognisers or aligners.

### Cohere recognition and alignment

Both [Cohere Transcribe 2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) and [Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) cover Arabic, Dutch, English, French, German, Greek, Italian, Japanese, Korean, Mandarin, Polish, Portuguese, Spanish and Vietnamese. The reference implementation times Chinese and Japanese by token. Preserve the mapping to the original text and verify useful selection units before offering word cuts.

1. Run the audio encoder once per window. Produce a verbatim transcript and keep the evidence for alignment. For a supplied transcript, skip generating text.
2. Follow [the published timing method, section 2.2](https://arxiv.org/abs/2612.19230). The connectionist temporal classification (CTC) head matches text to approximate positions on an 80 ms grid. A second head scores likely starts and ends every 10 ms. Refine neighbouring boundaries together, preserving their order. The grid spacing describes resolution. Measure accuracy independently.
3. Check native inference against the reference path using `return_alignment_logits=True` or `get_alignment_logits` for supplied text. The coarse `return_word_timestamp_logits=True` path omits the boundary scores. Verify both outputs, chunk offsets and unaligned words after conversion or quantisation. Keep unsupported words visible and flag a failed refinement.
4. For a correction, reuse valid scores for that window or recompute only that audio. Never regenerate the editor's corrected text.

### Russian experiment

In a tokenizer check, the published [full](https://huggingface.co/CohereLabs/cohere-transcribe-2.0/tree/main/alignment_tokenizer) and [Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano/tree/main/alignment_tokenizer) alignment vocabularies both used 12 byte labels for “привет”. Passing Russian text through Cohere's normal text alignment would require many labels per word. Test a narrower use of the acoustic boundary scores.

1. Take the Russian words and approximate times from [GigaAM v4](https://huggingface.co/ai-sage/GigaAM-v4) with [word timestamps](https://github.com/salute-developers/GigaAM). For a changed phrase, test matching the corrected text with Russian CTC scores. Old word positions cannot establish the timing of replacement words.
2. Run Nano's **own** encoder and boundary head on the same audio. Use the resulting start and end scores near the Russian positions. Keep the Russian text, constrain the search between trusted neighbours and respect manual timing.
3. Compare against unchanged GigaAM timings and [Qwen3 ForcedAligner](https://huggingface.co/Qwen/Qwen3-ForcedAligner-0.6B), which lists Russian. Use the same words for refinement comparisons. Evaluate corrections separately from timing the recogniser's original output.

**Open question.** Acoustic boundary prediction can run without Russian text. Its quality on Russian speech remains unproven. Keep the extra encoder pass only if it improves difficult boundaries and audible joins enough to justify the memory, latency and download. Choose one qualified path per task. Run competing methods only during evaluation. If none passes, keep the text and require timing review.

### Local execution and distribution

- Keep Lumit's FFmpeg reader, voice activity detection, [managed runtime](../crates/lumit-ml/Cargo.toml) and Addons. Borrow AutoSubs' bounded correction windows, token mapping and stale-result checks. Avoid a second runtime, a separate editor or a Python dependency in the application.
- Start with isolated microphones and existing speaker analysis. Run speaker identification only on request. Keep overlaps and unknown speakers visible. Speaker labels alone cannot separate mixed voices.
- Verify inference on each target device independently of Viewer acceleration. Record actual provider, precision and model revision with the analysis. Keep audio and transcripts local. Any future external translation service requires explicit opt-in and disclosure.
- Before distributing a pack, verify the licence of the exact weights, conversion, tokenizer and runtime. Pin versions and checksums, include attribution and assign upkeep. The [AutoSubs MMS conversion](https://huggingface.co/onnx-community/mms-300m-1130-forced-aligner-ONNX) carries a noncommercial label. Keep it as a research comparison.

## 7. Make repeated work cheap

Decode only the selected sound. Read bounded windows, keep the map back to source samples and share analysis across all uses of the same recording. Apply any normalisation to analysis audio only. Monitor through Lumit's original playback path. No new temporary WAV for a correction.

| Change | Work to repeat |
|---|---|
| Scroll, seek, change pages or reopen a project | Fetch visible text, word index and waveform tiles |
| Split, ripple, move, nest or change speed | Resolve affected occurrences and caption display ranges |
| Adjust caption density, punctuation or a style | Reflow affected captions, preserving manual breaks and overrides |
| Correct one phrase | Align a local window. Reuse acoustic scores if that backend supports it |
| Change speaker count or reassign a voice | Recluster cached evidence or update labels |
| Change the model preference, install an update or clear the cache | None. Keep current jobs on their original choice and preserve accepted results |
| Explicitly transcribe a passage again | Reuse matching audio and speech intervals. Compare before accepting changes |
| Change channel or replace audio | Analyse the new identity. Keep existing corrections available for reconciliation |

Persist the accepted words, manual edits, speaker names, coverage, cue relationships and animation references in the project. Keep decoded audio windows, speech probabilities, acoustic scores and speaker embeddings in a bounded, clearable local cache. Key each stage by its actual dependencies, including audio identity, stream, channel, range, sample mapping, model revision, provider, preprocessing and relevant settings. The existing head/tail fingerprint can locate candidates. Validate matching audio blocks before reusing trusted timing after a relink. A cache clear must preserve all accepted edits.

Use the existing speech worker, with cancellation and progress from the first job. Prioritise a correction, then the requested region and then the remainder. Publish complete, reconciled passages incrementally. Overlap windows for context, assign each boundary one owner and check repeated words at seams. Checkpoint coverage so cancellation, crash or model failure costs at most unfinished work. Group the user's job in history without absorbing unrelated edits. Resume only against matching media and options.

Keep sessions warm within the [memory budgets](13-PERFORMANCE-RULES.md). Let the memory governor evict cached scores under pressure. No model runs during frame evaluation or export. Reserve resources for playback and scrubbing, throttle bulk inference on contention and isolate a native model failure from the editor process where needed. Report queue delay, audio decode, recognition, alignment, speaker analysis and publication separately. Use bounded requests for visible passages and indexed search. A gesture should transfer only the affected ranges over the bridge.

## 8. Where being inside Lumit matters

| Workflow | Proposed behaviour |
|---|---|
| Find the best take | Extend [script matching](../crates/lumit-core/src/sequence/spoken/script.rs) into a take comparison. Search across a folder, stack alternate readings of one line, hear them with context and assemble a rough cut using ordinary linked clips. Keep the alternatives available after the first cut. Flag missing lines. |
| Align an existing script | Match paragraphs to the recording before word alignment. Keep ad-libs, omissions, repeated takes and out-of-order lines visible. Never force an entire script onto mismatching sound. Support a pasted correction, an imported transcript and an existing caption layer. |
| Edit an interview | Show simultaneous speakers on separate lines. Filter by microphone or speaker. Keep overlapping contributions separate even when one is visually collapsed. Decide whether to remove the exchange, mute one voice or cut just the selected material. |
| Design kinetic text | Let the existing [spoken-word selector](../crates/lumit-core/src/text/spoken.rs) drive a highlight, reveal or per-word animation. Reference a spoken onset, end or duration from a text animator, keyframe or node input. Reuse normal curves and offsets. Keep authored motion when reflowing captions. |
| Make multiple deliverables | Make a short cut from selected quotes. Derive a verbatim caption version, a compact version and a translated version. Link translations to source passages. Measure dubbed dialogue separately. Share source corrections, keep independent line breaks and styles and flag translations affected by a source change. |
| Record a pickup | After a recording closes, analyse the new take, compare it with the original line and audition a replacement. Preserve surrounding cuts and offer to relink word references by reviewing the matched phrase. |

Deliver reliable word editing and captions first. Defer automatic pickup matching, additional speaker models, translation services and general property bindings until the basic edit survives revision.

## 9. Implementation order and exit conditions

Keep changes small and reviewable. The first two steps measure feasibility without changing the project format or shipping model packs.

| Order | Work | Evidence required to move on |
|---|---|---|
| 0 · Measure | Freeze a small annotated reference set. Run current Lumit and AutoSubs on identical audio. Compare Premiere on matching recordings where available. | Reproducible word timings, actual edit points and caption intervals scored separately. Keep difficult examples for repeat runs. |
| 1 · Prove timing | Compare both Cohere variants in English and the Russian and bilingual paths in [section 6](#6-speech-models). Test native inference, corrections and language detection. | Document quality, coverage, latency, memory and distribution constraints for each candidate. Enable automatic word editing only for languages and tasks that pass. |
| 2 · Establish ownership | Give source words stable IDs, separate stream/channel transcripts and one mapping into the edit. Adapt existing consumers first. | Round-trip two microphones, two uses of a line, a split through a word, undo and relink. Reopen without models. |
| 3 · Complete one editing loop | Connect the qualified paths to the shared job, device preference, Transcribe sheet, Transcript, Captions and waveform. | Correct “team ups”, undo during inference, edit it again, split a caption and drag a boundary. Reopen. Check the neighbour, other mic, other caption version and existing cuts. |
| 4 · Scale to a programme | Prioritise ranges, checkpoint completed passages, share analysis and virtualise long text. Add speaker identification and test cancellation across long jobs. | Edit a five-hour recording while analysis continues. Seek to hour four. Interrupt, resume, evict caches and prove no accepted edits disappear. |
| 5 · Cut with confidence | Insert, lift, ripple, move, restore, shorten pauses and review fillers. Use normal linked selection, layer locks, sync and undo. | Compare audition with the committed edit under overlap, music, linked and independent sound, offsets, nesting and Retime. |
| 6 · Finish and revise | Caption variants, source-aware reflow, spoken-word animation, reference repair and interchange. | Complete [the acceptance edit](#1-the-edit-we-should-be-able-to-make) in the Viewer, exported file and reopened project on another device. |

### Compatibility and cleanup

- Read existing source transcripts with their stream, speaker IDs, original word timings and corrections intact. Mark old timing as legacy when its origin is unknown. Preserve existing animation playback. Offer **Realign existing text** without re-recognition. Show a comparison before replacing edited results.
- Preserve existing caption layers, detached subtitles, styling, cue intervals and hand animation. Link legacy words only when the source correspondence is unique. Keep ambiguous captions independent pending review. Version the file format and prevent older writers from silently stripping these relationships.
- Keep SRT and WebVTT for cue exchange. Add a versioned word-level interchange document for AutoSubs and Lumit with source identity, stream, time base, offsets, original/corrected text, language, speakers, timing origin, confidence, cue mappings and overrides. Validate imports. Do not claim that SRT or ordinary timeline interchange preserves word bindings.

Retire the following paths as their replacements land. Keep existing file readers.

| Current issue | Replacement |
|---|---|
| [One transcript](../crates/lumit-core/src/transcript.rs) can replace another microphone's words. The [job](../crates/lumit-bridge/src/speech/job.rs) can infer a stream from placement order. | Bind each request to the selected recording, stream and channels. |
| [Transcript](../crates/lumit-bridge/src/api/cut/transcript/words.rs) and [caption corrections](../crates/lumit-bridge/src/captioning/edit.rs) can divide time evenly or by word length. | One correction command. Keep unresolved timing explicit. |
| [Speech analysis](../crates/lumit-ml/src/speech/run.rs) can insert a zero-confidence “um” into a gap. | Preserve unrecognised sound for review. Keep it out of caption text and automatic deletion. |
| [Transcript](../crates/lumit-core/src/sequence/spoken.rs) and [caption display](../crates/lumit-core/src/captions/show.rs) project timing separately. | One placement mapping shared across consumers, including Retime. |
| [Transcript](../flutter_ui/lib/panels/transcript_panel_frb.dart) and [Create captions](../flutter_ui/lib/shell/create_captions_dialog_frb.dart) offer different analysis choices. | Remove duplicate entry logic and largest-pack selection. Creating another caption style reuses the transcript. |

## 10. How we choose the defaults

**Reference material.** Use consented, local recordings. Start with clean and fast conversational English and Russian, then mixed language, names, slang, numbers, false starts, unspaced scripts, quiet speech, long silence, music and game sound, crosstalk, separate microphones and different sample rates. Include intentionally incorrect text. Use a short annotated passage, a ten-minute interview, the [long-form reference composition](13-PERFORMANCE-RULES.md) and a five-hour recording with known checks near the start, middle and end. Keep private audio and transcripts out of source control.

### Three comparisons

1. **Words.** Use [FA-Bench](https://arxiv.org/abs/2609.32396) as a reference for consistent normalisation and scoring. Fix the audio, channel, range and transcript for each comparison. Score recognition separately, including names, missed negations, hallucinations and retained hesitations. Compare automatic language detection with the correct language supplied.
2. **Timing.** Align identical human-corrected text first. Repeat on actual recognition output and deliberately wrong text. Have two listeners mark plausible starts, ends and uncertain regions. Record disagreement. Report early and late errors for each edge, median, 95th percentile, percentage within one frame at the stated frame rate, rejected words and coverage by language.
3. **Edits.** Audition the actual splice blind, including weak consonants, breaths, laughter and rapid exchanges. Compare the same selected words across tools. Where possible, collect [Premiere source transcript times](https://developer.adobe.com/premiere/uxp/ppro-reference/classes/transcript), resulting sequence cuts and caption holds independently. A good splice can fall outside the spoken interval. Treat Premiere as an editing reference. Its language packs alone cannot establish its runtime algorithm.

**Regression case.** In an isolated AutoSubs alignment probe, adding one second of trailing silence moved the final word end by one second in all six synthetic examples. Allowing unmatched audio after the last word reduced the shift to 0–20 ms, yet signal remained beyond several proposed edges. Use human annotations to check whether the stable edge still clips speech. For every candidate, vary leading and trailing silence, window offsets and following speech while keeping the spoken samples fixed. Also check words spanning analysis windows.

### Initial targets

Confirm these against the baseline and listener agreement before using them to qualify a language.

| Measure | Initial target |
|---|---|
| Integrity | Zero invented measured timestamps, stale commits, overwritten manual pins or changed neighbour times in the correction suite. Zero deleted protected material. |
| Alignment | On clear, agreed boundaries, median absolute error at most 40 ms and 95th percentile at most 120 ms for both starts and ends. Publish coverage and rejected words alongside error so rejecting hard cases cannot win. |
| Editorial quality | Report word or character error, false filler removals, speaker error, missed overlap and audible damage per 100 proposed joins alongside accepted and rejected counts. Review every false removal. Keep uncertain joins out of batch acceptance. |
| Responsiveness | Next-frame response to typing, seek and word selection. Target a warm correction of up to five seconds of speech in under 500 ms at the 95th percentile on the reference desktop. Separate queue time and cold model load. |
| Long-form analysis | Target the first usable passage within five seconds on a warm worker and at least 10× real time for sustained recognition plus alignment on the reference desktop. Report untrimmed duration and speech duration, with speakers on and off. |
| Concurrent editing | Meet the existing [UI, playback, scrub and sync budgets](13-PERFORMANCE-RULES.md) during background work. Measure dropped frames, audio underruns, CPU, GPU, VRAM, RAM and disk. Cap working memory independently of recording duration, apart from the retained document and index. |
| Reuse | Zero inference on a page switch, zoom, ordinary timeline edit, caption reflow or reopen. Zero whole-file reruns for a local correction. Verify with stage counters. |

### Devices and recovery

- Repeat cold and warm tests with the same media and settings on Windows, Linux and macOS. Record the actual inference provider. Check Studio and Lantern. Keep automated playback silent.
- Before mobile rollout, measure Nano on real devices under sustained load, including heat, power, speed, memory pressure and interruption.
- Move a saved project between full, Nano and model-free installations. Compare word IDs, exact times, manual edits, caption output and animation. Exercise offline startup, failed downloads, device loss, media relinking, interrupted saves and force-close during alignment.

## 11. Implementation map

| Responsibility | Starting point |
|---|---|
| Analysis, runtime and model packs | [Speech](../crates/lumit-ml/src/speech/mod.rs), [model session](../crates/lumit-ml/src/session.rs), [manifest](../crates/lumit-ml/src/manifest.rs) |
| Jobs, recovery and revision checks | [Speech job](../crates/lumit-bridge/src/speech/job.rs), [transcript API](../crates/lumit-bridge/src/api/transcript.rs), [shared progress](../flutter_ui/lib/state/transcription.dart) |
| Source data and time mapping | [Transcript](../crates/lumit-core/src/transcript.rs), [spoken sequence](../crates/lumit-core/src/sequence/spoken.rs), [caption projection](../crates/lumit-core/src/captions/show.rs) |
| Editorial commands | [Transcript operations](../crates/lumit-bridge/src/api/cut/transcript.rs), [word corrections](../crates/lumit-bridge/src/api/cut/transcript/words.rs), [caption editing](../crates/lumit-bridge/src/captioning/edit.rs) |
| Presentation and delivery | [Caption grouping](../crates/lumit-core/src/captions/cues.rs), [spoken text](../crates/lumit-core/src/text/spoken.rs), [transcript export](../crates/lumit-bridge/src/transcript_export.rs) |

For comparison, start in the AutoSubs app at `models.json`, `src-tauri/crates/transcription-engine/src/{engine,align}.rs`, `src-tauri/src/editor_audio.rs`, `src/utils/{word-timing,edit-alignment}.ts` and `src/contexts/SubtitleDocumentContext.tsx`. Reuse the behavioural cases in its alignment, subtitle edit and playback-follow tests. Check the provenance of each implementation before porting it.
