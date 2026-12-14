# Speech, editing and captions in Lumit

**Design proposal · for review before implementation**

An editor should be able to find a line in five hours of material, make a cut by reading it, correct a name, animate a word and change the edit again. Each step should leave the others editable. The editor should never have to export a mix to start, maintain two copies of a transcript or choose the right workspace in advance.

The central decision is to **measure speech against the recording once and let the edit decide where each word plays**. Keep the words, the uses of those words and what the audience reads distinct. This extends [editing across workspaces](cut-editing-design.md).

**What I would build first.** Correct one phrase in a recording used twice. Hear it, fix it, see the two uses update and animate one of them. Undo halfway through the correction and reopen. Prove this with the current recogniser and one new aligner before investing in more models.

| What you want to review | Start here |
|---|---|
| How this feels to edit | [Walk through one edit](#1-the-edit-we-should-be-able-to-make) · [Decide what each action changes](#3-what-an-edit-means) |
| Why the same work survives every page | [Ownership and timing](#4-data-and-timing) · [Corrections and cuts](#5-alignment-is-a-separate-job) |
| Which parts of AutoSubs to bring over | [Comparison](#2-what-to-carry-forward) · [Models](#6-proposed-model-stack) · [Performance](#7-make-repeated-work-cheap) |
| What makes this worth doing | [Native workflows](#8-where-being-inside-lumit-matters) · [Milestones](#9-implementation-order-and-exit-conditions) · [Proof](#10-how-we-choose-the-defaults) |

## 1. The edit we should be able to make

1. Import a long recording with game sound, a host microphone and a guest call. Choose the two voices by listening to a short preview. Name the host microphone once. Start with the selected region, continue through the rest of the recording in the background and begin reading the first completed passage immediately.
2. Search for “watch the fight”. Audition three takes on the source waveform, pick the second one and append it to the composition. Use it again for a cold open. A click seeks without starting playback. Space plays from there. Selecting words shows the corresponding waveform and highlights the affected clips.
3. Correct “team ups” to “teamups”. Both uses of the spoken line update. The corrected word is checked against its own audio and the surrounding words keep their times. Change just the opening caption to “WATCH THIS”. Neither the interview transcript nor the other use changes.
4. Remove a false start. Hear the proposed join with a little context first. Spot that the guest talks over it. Keep the guest, shorten the host pause, preserve the picture cut and leave the music running. Undo the operation in one step.
5. Split a caption before “fight”, move one word to the previous caption, adjust a line break and drag the entrance a little early. Highlight “fight” as it is spoken. Use that same word to start a title animation and a glow, then offset the glow by two frames.
6. Open the nested composition, adjust the title, return to Cut, slip the second take and add a speed ramp. Move the dialogue earlier than the picture in Audio. Check the caption, highlight and glow against the new sound. Close, reopen on a machine without speech models and export the same result.

This is the acceptance edit. Repeat it with a short recording first, then with the long recording. Each milestone below should deliver a usable part of this edit.

## 2. What to carry forward

The comparison uses the working AutoSubs fork, including its local subtitle editor changes. Its older overview describes a different timing pipeline. The implementation and edit tests are the reference.

| Area | Keep or adapt | Change for Lumit |
|---|---|---|
| Recognising words | AutoSubs model catalogue, language filtering, local inference and vocabulary hints | One capability list for all entry points. Recognition produces source-language text and candidate passages. Recognition timestamps can guide a search window. They cannot silently become final alignment. |
| Measuring word times | AutoSubs mandatory audio alignment for word-level output, text normalisation, bounded correction windows and stale-result checks | Measure the changed phrase alone. Keep useful text, good timings and completed passages if one passage fails. Allow a human to set a boundary explicitly. |
| Subtitle editing | Word seeking, current-word follow, split between words, move an edge word, punctuation controls, waveform audition and preserving translation source text | Use Lumit's player, waveform, selection, commands and undo. Every workspace sees the same edit. |
| Long recordings | Lumit's streaming audio reader, local model packs, source-time transcripts, cache and background jobs | Prioritise interesting ranges, checkpoint work and reuse analysis by stage. Avoid a full recording in RAM, a new player or a temporary audio export per correction. |
| Picture, sound and motion | Lumit's linked edits, source mapping, timed Text layers, speaker labels, caption layout and spoken-word selectors | Give each use of a word an address so a title, a caption or a sound can follow just that use. |

### Problems to resolve at the source

- [The document](../crates/lumit-core/src/transcript.rs) currently keeps one transcript per footage item. The transcript names one stream. [The job](../crates/lumit-bridge/src/speech/job.rs) can select a stream, but its default scans for the first matching use in the project. Choosing the other microphone must never replace a good transcript or depend on layer order.
- [Transcript corrections](../crates/lumit-bridge/src/api/cut/transcript/words.rs) can divide an interval evenly. [Caption corrections](../crates/lumit-bridge/src/captioning/edit.rs) can apportion time by word length. Remove both estimates from speech editing. A plausible timestamp can still cut off a syllable.
- [Speech analysis](../crates/lumit-ml/src/speech/run.rs) can write a zero-confidence “um” into a voiced gap. Preserve the sound as **unrecognised speech**. It may be a breath, laughter, a proper noun or someone else speaking. Keep it out of automatic removal and captions.
- [The composition transcript](../crates/lumit-core/src/sequence/spoken.rs) and [caption display](../crates/lumit-core/src/captions/show.rs) have different paths for finding speech in the edit. The former skips some retimed footage and only reads forward runs of a ramp. [Caption creation](../crates/lumit-bridge/src/captioning/make.rs) copies selected words. Consolidate the time mapping and give caption edits explicit ownership.
- [Transcript](../flutter_ui/lib/panels/transcript_panel_frb.dart) and [Create captions](../flutter_ui/lib/shell/create_captions_dialog_frb.dart) expose different transcription choices. Keep one set of options and one progress view. Creating another caption style should cost no recognition work.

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

**The safe default depends on where you type.** Editing a transcript corrects the recording. Editing a caption changes that caption. Offer **Correct transcript** from the caption menu and **Edit caption** from the transcript. A source view never cuts the recording. In the composition view, Delete with a word selection uses the existing editing command. Inside a text field it edits characters. During playback, follow the current word until the editor scrolls, selects or types.

### Shared interface

- **Transcribe** opens the same compact sheet from Project, a source, an audio selection, Transcript or Captions. Show the chosen sound, range, language and speakers. Offer audio audition, channel selection, expected words and model details on demand. A saved selection can remember named microphones. A different file must verify its channel mapping.
- **Transcript** shows Source or Composition with the same word selection. Source can span a bin for search. Composition follows the current edit. Keep selection, scroll and playhead when switching pages. Show a small status only where a passage is pending or uncertain. Use the existing waveform for precise work.
- **Captions** shows the currently selected language and version. Keep direct word operations, manual breaks, reading speed, speaker labels, punctuation, emphasis and style. Show proposed reflow on the affected passage before overwriting manual grouping. Keep the same Text controls in Cut and compositing.
- **Audio** exposes the same selection on the waveform with spoken boundaries, room to drag, a short loop and a way to audition the proposed join. The graph and Inspector can reference a word without making another copy of its text.
- Reuse existing panels, shortcuts, transcript search, timeline regions, waveform tiles, snapping and playback. Show the result in Studio and Lantern at narrow widths. No second transport, new workspace or permanent row of model controls.

## 4. Data and timing

| Owner | Stores | Example |
|---|---|---|
| Recording | Stable footage ID, audio stream and channel selection, source sample clock, media revision and analysis coverage | Host mic, left channel |
| Source transcript | Stable passage and word IDs, exact source spans, original and corrected text, language, speaker, provenance and revisions | The word “fight” belongs to this recording |
| Occurrence in the edit | A reference through the composition, nesting path, clip or layer placement, active angle and time mapping | The second use of “fight” after the speed ramp |
| Caption version | References to words or passages, grouping, displayed text, optional local overrides, language, emphasis, layout and entrance/exit offsets | A short English caption for the cold open |
| Animation or edit reference | Target occurrence, word or passage, start or end, offset and attachment policy | Start the glow two frames after this occurrence begins |

Persist source-relative time using Lumit's rational time types. Map decoded samples through stream timestamps, source offsets and resampling exactly once. Record model resolution separately. A timestamp stored on a 16 kHz grid does not imply sample-accurate recognition. Convert to picture frames only for an action that needs picture frames. Sound-only trims keep their sample positions.

**Identity survives editing.** Stable IDs belong to the document. Array positions, filenames and text matches are unsuitable identities. A word reused twice has one source ID and two occurrences. A split preserves the surviving occurrence or creates explicit children with lineage. Copying produces a distinct placement. When “team ups” becomes “teamups”, retain a mapping from both old words to the new span. A reference to the old first onset or last end can follow. An ambiguous reference to the deleted internal boundary needs review. Undo restores the original IDs and bindings.

**One mapping for every reader.** Rust resolves a word through the audible source, trim, slip, speed, nested composition, multicam angle and placement to zero, one or several intervals. Use the same result for highlighting, captions, snapping, searching, selecting, text animations and export. Compute it once per affected range and revision. Cache projected intervals separately from source analysis.

- A split through a word shows only its surviving sound. Coalesce adjacent continuous pieces for reading. A partial syllable at a cut is not a new complete word.
- A forward ramp maps the start and end separately. A hold creates no repeated speech. A reversed section remains inspectable in Source and has a visible reverse interval in the composition. Do not offer forward dialogue cuts on backwards sound. A repeated forward run can yield another occurrence.
- Follow the audible placement across unlinking, J/L cuts and independent audio moves. A muted layer remains available to inspect. The composition's audible view respects mute, solo and angle selection. Auditioning a sidechain never rewrites the transcript.
- A source transcript follows the original recording through gain, EQ and ordinary processing. Existing audio latency compensation determines where that sound is heard. For a delay, a processed voice or a bus with no unique source mapping, offer explicit analysis of a versioned mix. A mix result supports review and captions. It cannot authorize a source cut by guessing which input spoke.
- When a target disappears, hide its dependent occurrence for that interval and expose a broken reference for repair. Never retarget by searching for the same spelling elsewhere. Let the editor deliberately detach a caption or bake an animation into ordinary editable keys.

## 5. Alignment is a separate job

Recognition answers **what might have been said**. Forced alignment takes the proposed words and a piece of audio and estimates **where those words were spoken**. An aligner can assign times even to a bad sentence. A successful model call alone is insufficient evidence for a cut.

| What the editor sees | What Lumit knows | Available actions |
|---|---|---|
| Draft | Text and a rough passage interval | Read, search, correct, audition the passage and export text |
| Timing | A new correction is being measured | Keep editing. Unaffected words remain usable |
| Ready | Validated audio alignment, or an explicitly confirmed manual span | Word cuts, highlights, snapping and animation |
| Review | Weak match, overlap, missing audio, unsupported language or an ambiguous replacement | Listen, retry the phrase, set edges manually or keep it as display text |
| Detached caption | An authored or imported interval independent of source words | Ordinary caption editing, styling and cue-level export |

Store timing origin separately from status. Distinguish machine alignment, manually set edges, legacy estimates and imported timings. Keep recognition confidence separate from alignment quality. A score of zero is never a substitute for missing data.

### A correction from keystroke to commit

1. Commit the text immediately. Compare spoken units, preserving original Unicode, punctuation, casing and the mapping from visible characters to spoken units. Handle contractions, numbers, acronyms, mixed languages, right-to-left writing and languages without spaces. “$20” may map to two spoken words. A changed token count alone cannot decide equivalence.
2. Keep unchanged word IDs and times. If pronunciation or word boundaries changed, invalidate only the affected timing and dependent uses. Wait for the text commit before starting model work, including when the editor uses an input method that composes several keystrokes into one character.
3. Use the nearest trusted words and manual pins as boundaries. Follow the fork's initial limit of up to one second of extra audio on each side, bounded by the recording and neighbouring words. Use cached acoustic scores when valid. If there is no space or a phrase crosses a discontinuity, offer a wider passage for review.
4. Check language support, token coverage, matching evidence, order, finite positive duration and bounds. Compare to the surrounding speech and silence. An invented sentence, a skipped negation or uncertain overlap should be reviewable. Never divide the interval by character or word count. Keep uncertain audio out of bulk removal.
5. Apply only if the target source revision, text, channel, timing anchors and job token still match. If a neighbour changed, recompute the window. An intervening trim changes the occurrence mapping only. Undo or relink discards stale work. One correction is one undo step, including its derived timing, even if later edits have landed. Redo uses the measured result when still valid.
6. Preserve unresolved corrections through save and recovery. Export plain text freely. Static captions and subtitle files need valid cue intervals. For a requested word animation with missing timing, identify the affected cues and offer review or an explicit static version. Unrelated exports remain available.

### A cut is a different decision

Keep the aligned speech span, the suggested media cut and the caption's display interval independent. For a cut, look for a quiet join between words, preserve breaths and consonants, give the editor handles and audition the splice. Reuse the existing short anti-click fade where appropriate. Show both sides of any overlap, protected layers, linked picture and ripple recipients before applying a bulk edit. A selection that would lose someone else's words needs a decision. A change to the selection or edit invalidates its preview.

For **shorten pauses**, set the amount of silence to leave and respect speaker changes. For **remove fillers**, separate actual words, repetitions and uncertain sounds. Audition, exclude individual suggestions and commit accepted changes as one transaction. Reuse the [existing editing commands](../crates/lumit-bridge/src/api/cut/transcript/edits.rs) for preview, commit, undo and restoration.

## 6. Proposed model stack

Keep local execution, the installed Whisper packs and Lumit's Addons manager. Separate recognition, alignment, speech detection, speaker analysis and translation in the [manifest](../crates/lumit-ml/src/manifest.rs). Select by language, requested task, device, memory, licence and measured results. A larger download is a poor selection rule. Expose one recommended setup, plus the actual models, download sizes and execution devices under advanced options.

The fork's aligner uses **connectionist temporal classification (CTC)**. A model scores speech sounds or written units at short intervals. The aligner searches those scores for the sequence that best fits the supplied text. Keeping the scores for a recent passage can make the next correction cheap. Each adapter must declare its own timing resolution, writing systems, normalisation rules and limits.

| Job | First comparison | Decision to make |
|---|---|---|
| Audio and silence | Keep Lumit's FFmpeg reader and Silero voice activity detection. Record voiced intervals, silence and uncertain sound independently. | Tune boundaries on speech over music, game sound, laughter and rapid exchanges. Keep original time across skipped silence. |
| Recognition | Baseline the installed quantised Whisper Large v3 Turbo. Compare the fork's [Parakeet TDT v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) and [Orukeet](https://huggingface.co/oruk/orukeet) candidates on the same recordings. | Try Parakeet first for English and Russian. Keep Whisper as the multilingual reference. Test [GigaAM v3](https://huggingface.co/ai-sage/GigaAM-v3) on Russian. Treat the fork's catalogue ratings as hypotheses. |
| Local word alignment | Adapt the fork's token mapping and constrained CTC alignment. Evaluate [wav2vec2 Base 960h](https://huggingface.co/facebook/wav2vec2-base-960h) for English and the GigaAM v3 CTC variant for Russian as sources of acoustic scores. | Prove tokenisation, blank IDs, frame stride, model export parity, normalisation and boundary quality per language. Both candidates need qualification as aligners. |
| Multilingual alignment | Benchmark [Qwen3 ForcedAligner 0.6B](https://huggingface.co/Qwen/Qwen3-ForcedAligner-0.6B) as a separate adapter. Its [published coverage](https://github.com/QwenLM/Qwen3-ASR) includes English and Russian among eleven languages. | Compare quality, cold start and edit latency. Verify native packaging independently. Its timestamp model has a different interface from CTC. Never require Python in the editor. |
| Speakers | Prefer known isolated microphones. Compare today's 3D-Speaker embeddings and clustering with [Nemotron 3 Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization) and [pyannote Community 1](https://huggingface.co/pyannote/speaker-diarization-community-1). | Measure speaker confusion, bleed, overlap and cross-file consistency. Keep simultaneous turns and unknown speakers. Identifying simultaneous speakers cannot recover two clean transcripts from one mixed signal. |
| Translation | Group aligned source words by sentence and speaker, then translate. Keep the original text, links and language. | Translated text inherits passage intervals only. For a dubbed recording, align the dub separately. Any external translation service requires explicit opt-in and disclosure of what leaves the machine. |

**Model distribution is a release gate.** The exact [MMS alignment pack used by AutoSubs](https://huggingface.co/onnx-community/mms-300m-1130-forced-aligner-ONNX) is marked CC BY-NC 4.0. Keep it out of the default editing path. A separate download does not resolve the usage question. Check terms for each original checkpoint, conversion, tokenizer and native library, including the [Parakeet conversion](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3) and Orukeet's share-alike terms. Pin reviewed revisions and checksums, include attribution and record upgrade ownership. No model is selected for distribution by this proposal.

For a language without a qualified aligner, preserve recognition, passage review and manual timing. Show the capability before download. Never substitute estimated word times without the user's knowledge. Expand the model catalogue only when a pack wins a specific language, hardware or task comparison. Moonshine, SenseVoice, Canary, Cohere and Omni-ASR remain candidates.

### Runtime and hardware

Keep one managed inference runtime per worker. The fork uses `whisper-rs` and `transcribe-rs` plus an ONNX Runtime wrapper pinned to a different release candidate from Lumit's [dynamic runtime](../crates/lumit-ml/Cargo.toml). Adapt the algorithms and model contracts behind Lumit's interfaces. Avoid importing Tauri, its global backend switches, its installer or a second set of runtime DLLs.

Benchmark the existing ONNX Whisper path, then a [whisper.cpp](https://github.com/ggml-org/whisper.cpp) Vulkan build on Windows and Linux with a matching Whisper model. Compare a CUDA path on NVIDIA where practical and Metal on Apple hardware. Test ONNX models separately with actual available providers. Vulkan rendering does not automatically accelerate speech models. Record device and precision for every stage, including CPU execution. A device change must be visible and reproducible. Pick defaults only after measuring transcription and concurrent editing together.

## 7. Make repeated work cheap

Decode only the selected sound. Read bounded windows, keep the map back to source samples and share analysis across all uses of the same recording. Apply any normalisation to analysis audio only. Monitor through Lumit's original playback path. No new temporary WAV for a correction.

| Change | Work to repeat |
|---|---|
| Scroll, seek, change pages or reopen a project | Fetch visible text, word index and waveform tiles |
| Split, ripple, move, nest or change speed | Resolve affected occurrences and caption display ranges |
| Adjust caption density, punctuation or a style | Reflow affected captions, preserving manual breaks and overrides |
| Correct one phrase | Align a local window. Reuse acoustic scores if that backend supports it |
| Change speaker count or reassign a voice | Recluster cached evidence or update labels |
| Choose another recogniser | Reuse audio and speech intervals. Compare a new candidate transcript with the edited one before applying it |
| Change channel or replace audio | Analyse the new identity. Keep existing corrections available for reconciliation |

Persist the accepted words, manual edits, speaker names, coverage, cue relationships and animation references in the project. Keep decoded audio windows, speech probabilities, acoustic scores and speaker embeddings in a bounded, clearable local cache. Key each stage by its actual dependencies, including audio identity, stream, channel, range, sample mapping, model revision, provider, preprocessing and relevant settings. The existing head/tail fingerprint can locate candidates. Validate matching audio blocks before reusing trusted timing after a relink. A cache clear must preserve all accepted edits.

Run cancellable background work in the existing job infrastructure. Prioritise a correction, then the requested region and then the remainder. Publish complete, reconciled passages incrementally. Overlap windows for context, assign each boundary one owner and check repeated words at seams. Checkpoint coverage so cancellation, crash or model failure costs at most unfinished work. Group the user's job in history without absorbing unrelated edits. Resume only against matching media and options.

Keep sessions warm within memory limits. Reserve resources for playback and scrubbing, throttle bulk inference on contention and isolate a native model failure from the editor process where needed. Report queue delay, audio decode, recognition, alignment, speaker analysis and publication separately. Use bounded requests for visible passages and indexed search. A gesture should transfer only the affected ranges over the bridge.

## 8. Where being inside Lumit matters

| Workflow | Proposed behaviour |
|---|---|
| Find the best take | Extend [script matching](../crates/lumit-core/src/sequence/spoken/script.rs) into a take comparison. Search across a bin, stack alternate readings of one line, hear them with context and assemble a rough cut using ordinary linked clips. Keep the alternatives available after the first cut. Flag missing lines. |
| Align an existing script | Match paragraphs to the recording before word alignment. Keep ad-libs, omissions, repeated takes and out-of-order lines visible. Never force an entire script onto mismatching sound. Support a pasted correction, an imported transcript and an existing caption layer. |
| Edit an interview | Show simultaneous speakers on separate lines. Filter by microphone or speaker. Keep overlapping contributions separate even when one is visually collapsed. Decide whether to remove the exchange, mute one voice or cut just the selected material. |
| Design kinetic text | Let the existing [spoken-word selector](../crates/lumit-core/src/text/spoken.rs) drive a highlight, reveal or per-word animation. Reference a spoken onset, end or duration from a text animator, keyframe or node input. Reuse normal curves and offsets. Keep authored motion when reflowing captions. |
| Make multiple deliverables | Make a short cut from selected quotes. Derive a verbatim caption version, a compact version and a translated version. Share source corrections, keep independent line breaks and styles and flag translations affected by a source change. |
| Record a pickup | After a recording closes, analyse the new take, compare it with the original line and audition a replacement. Preserve surrounding cuts and offer to relink word references by reviewing the matched phrase. |

These are ordered extensions. The first release needs reliable words, editing and captions before it needs automatic pickup matching or a general interface for binding arbitrary properties.

## 9. Implementation order and exit conditions

Keep the work local and split changes by behaviour. A row is a milestone, usually several small commits. Each one leaves an editor able to open, edit and export a project.

| Order | Work | Evidence required to move on |
|---|---|---|
| 0 · Measure | Freeze a small reference set. Record today's Lumit and the working AutoSubs fork with the same audio, language, channel and enabled stages. Save stage timings and inspect actual cuts by ear. | A reproducible baseline, failure examples and matching reference annotations. Compare whole workflows separately from isolated model tests. |
| 1 · Prove alignment | Keep the current recogniser. Try the two CTC language packs and the independent multilingual candidate against the same corrected text. Test native deployment before committing the project format to a backend. | One distributable candidate passes the timing and correction tests for each advertised language. Otherwise keep experimenting and withhold automatic word editing in that language. |
| 2 · Establish ownership | Give source words stable IDs, store separate stream/channel transcripts, implement timing provenance, correction history and a single mapping for occurrences. Adapt existing consumers first. | Open old projects and round-trip two microphones, two uses of a line, a split through a word, undo and relink. No model needed to open or play. |
| 3 · Complete one editing loop | Connect one qualified aligner, the shared correction command and background service to Transcript, Captions and the waveform. Kill both automatic timing estimators for new speech edits. | Correct “team ups”, undo during inference, edit it again, split a caption, drag a boundary and reopen. Check that the neighbour, the cut, the other mic and the other caption version survive. |
| 4 · Scale to a programme | Range-first analysis, cache dependencies, cancellation, resume, shared setup, virtualised text, stage progress, actual device reporting and speaker assignment. Qualify new recognisers and speaker models here. | A five-hour source is usable before the job finishes. Seek to hour four during analysis. Restart after interruption, evict caches and prove no accepted edits disappear. |
| 5 · Cut with confidence | Word-driven insert, lift, ripple, move, restore, pause shortening and review of fillers. Use normal linked selection, layer locks, sync and undo. Add audition and visible conflict previews. | Review hard consonants, breaths, overlaps, music underneath, linked and unlinked sound, offsets, nested compositions, angle changes and Retime. Compare the preview to the committed edit. |
| 6 · Finish and revise | Caption variants, source-aware reflow, translations, spoken-word animation, reference repair and interchange. Then extend script matching and take selection. | Complete the acceptance edit from section 1. Compare captions, audio and animation in the Viewer, exported file and reopened project on another machine. |

### Compatibility and cleanup

- Read existing source transcripts with their stream, speaker IDs, original word timings and corrections intact. Mark old timing as legacy when its origin is unknown. Preserve existing animation playback. Offer **Realign existing text** without re-recognition. Show a comparison before replacing edited results.
- Preserve existing caption layers, detached subtitles, styling, cue intervals and hand animation. Link legacy words only when the source correspondence is unique. Keep ambiguous captions independent pending review. Version the file format and prevent older writers from silently stripping these relationships.
- Keep SRT and WebVTT for cue exchange. Add a versioned word-level interchange document for AutoSubs and Lumit with source identity, stream, time base, offsets, original/corrected text, language, speakers, timing origin, confidence, cue mappings and overrides. Validate imports. Do not claim that SRT or ordinary timeline interchange preserves word bindings.
- Once the new path is qualified, remove automatic largest-pack selection, fake filler insertion, parallel correction algorithms and duplicated timing readers. Preserve existing file readers. Do not keep a second speech editor or an unlabelled timing fallback.

## 10. How we choose the defaults

**Reference material.** Use consented, local recordings. Start with clean and fast conversational English and Russian, then mixed language, names, slang, numbers, false starts, unspaced scripts, quiet speech, long silence, music and game sound, crosstalk, separate microphones and different sample rates. Include intentionally incorrect text. Use a short annotated passage, a ten-minute interview, the [long-form reference composition](13-PERFORMANCE-RULES.md) and a five-hour recording with known checks near the start, middle and end. Keep private audio and transcripts out of source control.

**Separate speed from trust.** Compare aligners on identical human-corrected text and recognisers against the same written reference. Run the combined workflow afterwards. Include names, omissions, false insertions, languages and speaker overlap separately. Have two listeners mark starts, ends and uncertain regions. Record their disagreement. Listen to the cut itself, especially final consonants and breaths. A faster model that consistently damages edits loses.

These are proposed targets. Baseline measurements and human annotation come first.

| Measure | Initial target |
|---|---|
| Integrity | Zero invented measured timestamps, stale commits, overwritten manual pins or changed neighbour times in the correction suite. Zero deleted protected material. |
| Alignment | On clear, agreed boundaries, median absolute error at most 40 ms and 95th percentile at most 120 ms for both starts and ends. Publish coverage and rejected words alongside error so rejecting hard cases cannot win. |
| Editorial quality | Measure word or character error, names, false filler removals, speaker error, missed overlap and audible damage per 100 proposed joins. Review every false removal. Keep uncertain joins out of batch acceptance. |
| Responsiveness | Next-frame response to typing, seek and word selection. Target a warm correction of up to five seconds of speech in under 500 ms at the 95th percentile on the reference desktop. Separate queue time and cold model load. |
| Long-form analysis | Target the first usable passage within five seconds on a warm worker and at least 10× real time for sustained recognition plus alignment on the reference desktop. Report untrimmed duration and speech duration, with speakers on and off. |
| Concurrent editing | Meet the existing [UI, playback, scrub and sync budgets](13-PERFORMANCE-RULES.md) during background work. Measure dropped frames, audio underruns, CPU, GPU, VRAM, RAM and disk. Cap working memory independently of recording duration, apart from the retained document and index. |
| Reuse | Zero inference on a page switch, zoom, ordinary timeline edit, caption reflow or reopen. Zero whole-file reruns for a local correction. Verify with stage counters. |

Use the same media and quality settings, cold and warm runs, repeated trials and the actual provider on Windows, Linux and macOS. Qualify each platform separately. Test offline startup, missing packs, a failed download, device loss, missing media, an interrupted save, force-close during alignment and reopening without inference hardware. Check both UI styles and use silent output for automated runs.

## 11. Implementation map

| Responsibility | Starting point |
|---|---|
| Analysis, runtime and model packs | [Speech](../crates/lumit-ml/src/speech/mod.rs), [model session](../crates/lumit-ml/src/session.rs), [manifest](../crates/lumit-ml/src/manifest.rs) |
| Jobs, recovery and revision checks | [Speech job](../crates/lumit-bridge/src/speech/job.rs), [transcript API](../crates/lumit-bridge/src/api/transcript.rs), [shared progress](../flutter_ui/lib/state/transcription.dart) |
| Source data and time mapping | [Transcript](../crates/lumit-core/src/transcript.rs), [spoken sequence](../crates/lumit-core/src/sequence/spoken.rs), [caption projection](../crates/lumit-core/src/captions/show.rs) |
| Editorial commands | [Transcript operations](../crates/lumit-bridge/src/api/cut/transcript.rs), [word corrections](../crates/lumit-bridge/src/api/cut/transcript/words.rs), [caption editing](../crates/lumit-bridge/src/captioning/edit.rs) |
| Presentation and delivery | [Caption grouping](../crates/lumit-core/src/captions/cues.rs), [spoken text](../crates/lumit-core/src/text/spoken.rs), [transcript export](../crates/lumit-bridge/src/transcript_export.rs) |

For comparison, start in the AutoSubs app at `models.json`, `src-tauri/crates/transcription-engine/src/{engine,align}.rs`, `src-tauri/src/editor_audio.rs`, `src/utils/{word-timing,edit-alignment}.ts` and `src/contexts/SubtitleDocumentContext.tsx`. Reuse the behavioural cases in its alignment, subtitle edit and playback-follow tests. Check the provenance of each implementation before porting it.

**First decision after the baseline.** Keep Whisper fixed and compare the resulting word boundaries, local edit latency and audible joins. If the alignment layer cannot reliably distinguish a correct phrase from an invented one, solve that before widening the model catalogue. The first end-to-end demonstration is a correction that survives another cut, another workspace and a reopen.
