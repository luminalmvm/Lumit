# Editing and compositing across Lumit workspaces

**Agreed direction.** Switch pages whenever you need a different tool. The edit you started stays yours to change. Make a composition when you want several things to behave as one, such as a title, logo and sound that form a reusable intro.

**First workflow to prove.** Type a title and fade it in on Cut. Open Nodes on that title to make it glow on a drum hit. Nudge the hit in Audio. Return to Cut, change the words and extend the title over the next shot. The original fade and the glow should still be editable, and the glow should follow the moved hit. The sections below propose how to get there.

## Available in the local build

A title or rectangle placed in Cut is an editable clip. Open its node graph to see the result against the programme, or open Audio to move the cue driving its effect. Returning to Cut restores the selected placement. Focus selected layers narrows the rows in Cut and Audio while keeping the programme picture and mix.

Clips can move into and out of a uniquely used shot with matching timing and geometry. Nesting preserves supported matte, parent and fixed post-fader bus connections. Lumit explains a connection or timing map it cannot carry before making the edit. The implementation and review table below also records the wider programme qualification still to do.

## What changes when the editor needs more room

| What the editor wants | What Lumit should change |
| --- | --- |
| More precise tools for this edit | Reveal the relevant panel here or switch layout with the same selection, property, playhead and occurrence. For example, open the exact opacity curve already keyed in Cut. The two endpoints, their interpolation and handles belong to that property in both places. |
| To concentrate on a few things in a busy timeline | Focus the selected elements in place. The timeline can show just their rows and the Viewer can keep showing the finished picture. The full mix keeps playing. Include a way to see what else contributes and return to the previous view. This is a navigation action with zero project edits. |
| To give several elements a common output, reuse them or retime them together | Make a composition deliberately. It gains its own contents, time and uses. Show exactly what enters it, what stays in the parent and how their connections will work. |

This distinction matters even with no compositing involved. An editor refining a dialogue cut may want only the two speakers' waveforms on screen, with the picture visible and the music audible. They should be able to do that as freely as a compositor can concentrate on two layers. Hiding unrelated rows, isolating what is seen or heard, and changing project structure are three different choices. Give each its own gesture.

## Starting point before the NLE changes

The Cut timeline shows the open composition. A picture or sound track can be a Sequence layer containing many clips. Cut also shows native picture layers as individual bars. A clip has its own source range, placement, Retime and effects. Its source can be footage, a composition or a solid. Cut already has source In and Out, insert, overwrite, roll, slip, slide, linked sound, regions, multicam and commands to make a composition from one or several clips. [Cut manual](../web-docs/src/content/docs/use/cutting.mdx) · [Clip model](../crates/lumit-core/src/sequence.rs)

The divide is visible in a single command. **Insert title** normally makes a Text layer on its own row. Choosing a graphics template for that command places a clip instead. In both cases the editor wants to type words, keep them over two shots, trim the end and reuse the result. Today the choice of how the title was made determines what sits under the pointer. [Title insertion](../flutter_ui/lib/panels/cut_insert.dart) · [Graphics template placement](../flutter_ui/lib/panels/template_place.dart)

Lumit already defines a workspace as an arrangement of panels. A layer's effect list and its node view address the same stack. Cut, the Audio timeline and the Mixer already offer controls for the same bus sends. There are also genuine boundaries. A node graph composition currently refuses layer commands, and Cut's selection-to-composition path clears parent and matte references on the copied rows. The layer Precompose command documents a different treatment for external links, including hidden duplicates. Any unification has to cover those behaviours as well as arranging the panels. [Workspaces](../web-docs/src/content/docs/use/workspaces.mdx) · [Node graph compositions](../web-docs/src/content/docs/use/node-graphs.mdx) · [Cut composition commands](../crates/lumit-bridge/src/api/cut/fold.rs) · [Layer precomposition](../web-docs/src/content/docs/use/compositions.mdx) · [Mix routing](../web-docs/src/content/docs/use/mixing.mdx)

## Timeline and composition

Start editing by dropping footage, placing sound or making a graphic. **New timeline** can be a shortcut for a composition with editorial defaults, including a picture track, a sound track and a Viewer. The same timing and export settings should be available on an existing composition. A project can hold a main edit, alternate cuts and reusable compositions. Opening Cut on an existing edit or Audio on an existing shot should require no decision about its future use.

Opening another workspace carries the current selection and time. It never implicitly wraps a shot, converts a graph into layers, or writes a second copy of the edit. The editor chooses when several elements should become one source. A timeline starting preset is cheap to change later. A second project-item type with its own time, undo and export rules would put that decision into every future feature and every project file.

| What the editor selects | What an edit affects |
| --- | --- |
| A clip | This use of the source. Framing, opacity, effects, sound gain, timing and exposed graphics controls belong here. |
| A track header in Cut | The corresponding layer and its whole output. A track effect can span many shots. |
| A composition opened as a source | Its contents, wherever that composition is used. Show its name and number of uses here. Offer **Make independent** on the placement when only one use should change. |

Two speakers can use the same lower third with different names. The editor changes each name in Cut. A designer opens the shared composition to change the entrance animation for both. One speaker can have a bespoke animation by making that placement independent. Lumit's existing graphics template controls already express the difference between the shared design and a value set on one placement. [Graphics templates](../web-docs/src/content/docs/use/graphics-templates.mdx)

### Keeping the same target across tools

Keep the current project edit, exact time, selection and undo history common to the workspaces. Let each layout remember useful view details such as mixer width, waveform zoom or expanded curve lanes. A timeline editor targeting a clip can ask for its effect nodes, a keyed property can open its curve, and a sound clip can reveal its mixer destination. When a panel cannot edit the selected object, retain that selection and offer the related target by name. Silently selecting the enclosing Sequence layer could turn a one-shot grade into a change to an entire programme.

Keep editing safeguards with the operation. Placing a clip in the programme stops at zero, even when the Cut timeline is docked beside the Mixer in a custom workspace. Offsetting a compositing layer can still put its animation before zero. Opening Cut on that composition should preserve the lead-in. Likewise, a layout can favour regions for cutting and leave the work area out of its toolbar. These choices keep each layout useful without rewriting someone else's work.

Some structures genuinely express different things. A branching graph can feed one image into three effects, and a sound bus can sum several speakers. An ordered row of clips cannot describe either topology by itself. In a layer edit, propose adding a node branch at the selected point in the effect stack. Keep the upstream picture feeding it and its output feeding the existing downstream effects. Clicking back into Cut leaves the branch editable. Lumit's Node graph effect already provides a layer-level insertion point. Extending this to the selected clip is a concrete prototype. [Node graph effect](../web-docs/src/content/docs/effects/utility/node-graph.mdx)

The reverse journey matters just as much. Someone who starts by building a node graph should be able to add dialogue at a time or cut to a second shot. The proposed first implementation would let them start an edit around the existing graph in one action. It would place the graph live at its original start, dimensions, rate and duration, and keep it available for editing. Creating that containing composition is a visible structural edit with one Undo. Opening Cut alone creates nothing. Test this path before considering any change to the stored graph and layer composition types.

## An everyday edit in Cut

1. Cut an interview on the first picture track. Bring the incoming speaker's sound in early. Put a still over the cut and drag its corners in the Viewer to frame it. The still covers the picture while the dialogue continues underneath.
2. Select a region spanning the cut, add a title and type in the Viewer. The region supplies its initial duration. With just the playhead, use the existing short title duration. Place the title on a compatible targeted picture track if the span is free. If it is occupied, preview an overlay on the nearest free track above it, creating one if needed. Deliberate insert and overwrite edits retain their own placement rules.
3. Add a rectangle behind the words on a track between the title and footage. Drag its bounds, set its fill, and fade it in. Selecting the rectangle shows geometry and fill. Selecting its track header shows what affects the whole track. When the still or footage sits under the rectangle, selecting that underlying clip in the timeline makes its own Viewer handles available.
4. Roll the interview cut under the title. The words keep their original interval. A group can move the title and rectangle together. Keeping a graphic attached to a particular shot as it moves is a separate, explicit relationship. A graphic that simply overlaps a shot acquires no such relationship. Speech captions keep their existing relationship to the speech.
5. Duplicate the ordinary title and change the words in the copy. The first title keeps its text. Split a title during an animation and both halves initially play exactly as before the split. These are editing operations the user can perform without knowing how a title is stored.

Cut needs direct access to text, simple shapes, stills, framing, crop, opacity, fades, clip effects, keyframes for common properties and audio gain. The Viewer manipulates the timeline selection and the adjacent controls show its editable properties. Use the existing text, shape, transform and effect editors underneath. Advanced path animation, expressions, matte construction and node wiring can open at the selected element when needed. A camera, light or bus keeps its own editing rules.

## Editing a full programme

**Choose a shot.** Open footage in the source view, mark a range, and send picture and sound together or separately to explicit destinations. The source marks belong to the footage. The region belongs to the Cut timeline. With a marked source and a timeline playhead, Insert and Overwrite have all the information they need. With both ranges marked and different lengths, Fit to fill is an explicit choice to change speed. Match frame should recover the original source frame even late in a long edit.

**Change the cut.** Track targeting answers where new material lands. Ripple participation answers which later material moves to keep sync. These are separate decisions. For example, an editor can target picture only for a cutaway, keep dialogue in sync on a later insert and hold a music cue at an absolute time. Start from Lumit's existing unlocked-track ripple behaviour. Give the editor a visible way to exclude the music from ripple while still adjusting its gain. A roll preview should show the outgoing and incoming frames together. Scrubbing and trimming take priority over background analysis.

**Finish and deliver.** Keep clip gain, track levels, metering and fades available while watching the programme. Regions serve looping, editing and range export in Cut. Offer an end that follows the last contributing picture or sound, and an authored end for black, silence or effect tails. An editable timeline preset could default to the former. Opening another workspace preserves that choice. Show the effective export range before writing the file so that a late music fade or a deliberately held final frame survives delivery.

## Sound throughout the edit

Give Audio as much authority to start and change an edit as Cut. For example, lay out speech, room tone and music in Audio, align an impact to a syllable, then open Cut and place the picture against that impact. Preserve the exact sound position when a picture tool displays the nearest frame. In the reverse direction, a J-cut and its linked picture arrive in Audio with the same offset, fades, clip gain and selected occurrence. Opening the Mixer on the dialogue track should put its fader, effects and destination in reach from either layout. [Audio workspace](../web-docs/src/content/docs/panels/audio.mdx)

The clip owns its trim, fades and gain. The sound layer or bus owns its effects and fader automation at that point in the mix. An editor can move an impact with a graphic while a music fade stays at a particular programme time. Carry the first relationship explicitly and leave the second on the music layer. A ripple preview should show what happens to affected sound and automation before the edit is committed. A layout change during playback continues the same transport and mix. Writing automation is an explicit editing gesture with a single undo entry for the pass. [Mixing and automation](../web-docs/src/content/docs/use/mixing.mdx)

When focusing on or opening a nested shot from the programme, keep monitoring the programme by default. Give the editor an explicit way to audition the selected sound or the child mix alone. Programme monitoring includes parent dialogue processing, room sends, music ducking and effect tails. It uses the parent mix once. A visual driven from dialogue should read the named dialogue signal, including its chosen processing point. Changing the monitoring view must leave both the driver and the export unchanged. Lumit's Audio level driver already recognises a clip, layer or composition as a source. [Audio level](../web-docs/src/content/docs/effects/drivers/audio-level.mdx)

## Opening a shot for compositing

**Edit this clip** opens the selected placement's properties or effect stack. Moving to a specialised workspace keeps that scope visible. **Open composition** enters an existing shared source. **New composition from selection** deliberately changes the timeline structure. Keep those three intentions distinguishable. Use the existing composition commands as the starting point. [Cut composition commands](../crates/lumit-bridge/src/api/cut/fold.rs) · [Layer effects and node graphs](../web-docs/src/content/docs/use/nodes.mdx)

For example, select the rectangle and the title and make a composition. The dialogue, still and interview remain in the parent edit. Inside the new composition, offer the isolated output and a view of that output in the parent at the chosen occurrence. The parent picture behind the graphic is viewing context. It must not become an input that gets composited a second time. Return to Cut at the same occurrence, frame, selection and timeline zoom. A group remains the lighter choice when the only intention is to move elements together.

The round trip has three acceptance conditions.

- **Picture and sound survive the operation.** Compare frames and audio across both boundaries, including transparency, layer order, clip and layer effects, dissolves and split audio edits. A matte outside the selection or an unselected layer between two selected layers can make a single replacement change the picture. Identify the specific dependency and offer a valid selection, or leave the edit intact. Keep audio routed and heard exactly once.
- **Time is unambiguous.** Enter at the source time corresponding to the chosen parent frame, including a slip, reverse, freeze or different frame rate. Retain the parent occurrence on return because several parent frames can show the same source frame. Keep available footage handles for subsequent trims. Changing a shared source's duration preserves the existing placements and neighbouring edits. Extending an individual placement is an editorial action.
- **Changes are reversible.** Making a composition or making a placement independent is one project undo step. Saving, reopening and recovery preserve the links, the per-placement values and the edit.

### Moving one element in either direction

An editor may discover halfway through that a logo outside a nested shot belongs inside it, or that a title inside should span the next cut. Provide **Move into composition** and **Move to parent** for the selected element and current occurrence. Keep both scopes accessible while choosing the destination. Moving the title out must work with the remaining contents still nested. Copying should be a separate, intentional action.

For a simple placement starting at 20 seconds, a logo appearing at 22 seconds moves inside at 2 seconds. Moving it back restores 22 seconds. Preserve its generator, effects and their order, masks, keyframes, tangents, expressions, reference targets, source handles and sound offsets. Map its timing and coordinate space through the actual placement, including source trims, scaling and Retime. Preserve the identity of an object that moves so other elements can continue to refer to it. An independent copy gets its own identity.

| What the move crosses | Proposed behaviour |
| --- | --- |
| A live matte, expression, audio driver, send or ducking source | Keep the relationship live. Where necessary, expose a named input or output on the composition and connect this use to the original source or bus. Surface any required connection for the editor. A shot heard through two parent buses must retain both paths, their levels and their positions relative to the faders. |
| A composition used more than once | Show the affected uses. Offer to make the current placement independent before a move that should apply only here. Moving one title into one parent must not remove it from another edit by surprise. |
| A freeze, repeated time, or a spatial or mixing operation that cannot be separated | Show the exact ambiguity. An animated title can have two different positions on two parent frames that map to the same frozen child frame. Keep the title live at its original scope and continue editing it in context. A move requiring a changed result needs an explicit choice. |

Use the same engine operation from the Cut timeline, layer Timeline and Audio timeline, with an undo entry for the entire transfer. Before committing, check the timing map, compositing order and sound connections affected by the move. Compare actual frames and samples in the regression fixtures. A cancelled or unsupported move leaves the editable project intact. An editor who only needs easier access to the title can always focus it in place.

## Implementation and review order

| Stage | Work | Evidence before moving on |
| --- | --- | --- |
| 1. Prove an idea can outgrow its first layout | Use one short edit. Type and key a title in Cut, refine the same curve and add a node branch in context. Start the sound edit in Audio, switch to Cut for picture, then return to the same mix. Also start with the graph and add an edit around it. | Workspace changes produce zero document edits. The existing keys and interpolation remain editable. Returning selects the same occurrence. At 48 kHz, place a transient 240 samples after a picture frame boundary. Its exported position stays 5 ms after that boundary through every layout change. |
| 2. Complete one ordinary edit | Prototype the interview, still, rectangle and two titles above. Compare a native graphics source with a lightweight internal composition for independently editable titles and shapes. Reuse Lumit's text and shape evaluation in both. | Finish the example from import to export in Cut. Duplicate and edit a title independently. Open an existing project with native Text and Shape layers and verify its original picture, timing and layer identities. |
| 3. Make timing predictable | Exercise source marks, picture and sound targeting, insert and overwrite, ripple cut and paste, roll, slip, slide, linked sound and track locks against the new content. Define which tracks participate in each operation. Show the resulting edit during a drag. | Cut a dialogue exchange with a J-cut and continuous music. Compare drag and keyboard results. Undo restores timing, selection and playhead. A locked track or invalid destination cannot cause a partial edit. |
| 4. Move material across a real boundary | Nest a graphic and its cue, move a logo in and the title back out, retain a live external matte and a parent bus send. Repeat on a reused child and a retimed occurrence. | Check the editable generators, keys and curves, the rendered frames and the exported audio including the reverb tail. Use a deterministic mix and compare samples. Check other uses, undo and reopen. A frozen child reports the ambiguous mapping and preserves the edit. |
| 5. Qualify a full programme | Exercise captions, multicam, graphics, dialogue and music mixing, media relinking, recovery and range and full exports together. Test long edits throughout development and repeat on the integrated build. | Reopen a multihour edit with thousands of cuts, scrub to a distant uncached frame, trim, ripple and play across a nested shot. Measure warm and cold paths separately. Verify export, audio sync and recovery with mixed source sizes and rates. |

For editable graphics on a Sequence layer, choose the representation after proving selection and editing across workspaces. A still already fits the footage source model. An inline graphics source would need save, copy and reference semantics. An internal composition can reuse layer authoring immediately but must earn its cost in file size, evaluation and project navigation. Measure both with repeated graphics and a large timeline. Either way, thousands of ordinary footage cuts should create zero additional compositions. Preserve existing standalone layers and their references when opening older files. [Sequence layers](../web-docs/src/content/docs/use/sequence-layers.mdx) · [Project glossary](01-GLOSSARY.md)

Use the existing long-edit budgets as targets on their reference hardware. They include 16 ms to commit and journal a trim or ripple delete, 8 ms for the engine side of the Cut read model, and a first scrub preview within 50 ms on desktop or 100 ms on laptop. Record time to the exact requested frame separately. A title edit should invalidate its affected output and uses. It should leave unrelated media's waveform and colour strip reusable. These are acceptance targets for the proposed work. [Performance rules](13-PERFORMANCE-RULES.md)

## What to borrow

Premiere gives an editor a clear gesture for replacing a selection with a live After Effects composition. Resolve makes the surrounding edit accessible while working in Fusion. VEGAS puts fades, gain and opacity directly on the item being edited. For Lumit these suggest purposeful nesting, a way back to the exact shot, and ordinary editorial controls within reach on the timeline. [Adobe Dynamic Link](https://helpx.adobe.com/premiere/desktop/use-premiere-with-other-apps/working-with-other-adobe-applications/replace-clips-with-a-dynamically-linked-after-effects-composition.html) · [DaVinci Resolve Fusion](https://www.blackmagicdesign.com/products/davinciresolve/fusion) · [VEGAS timeline editing](https://help.magix-hub.com/video/vegas/21/en/content/topics/events_intro.htm)
