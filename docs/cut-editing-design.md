# Editing and compositing across Lumit workspaces

**Agreed direction.** Switch pages whenever you need a different tool. The edit you started stays yours to change. Make a composition when you want several things to behave as one, such as a title, logo and sound that form a reusable intro.

**First workflow to prove.** Type a title and fade it in, in NLE. Open Nodes on that title to make it glow on a drum hit. Nudge the hit in Audio. Return to NLE, change the words and extend the title over the next shot. The original fade and the glow should still be editable, and the glow should follow the moved hit. The sections below propose how to get there.

## Shared editing model

A title or rectangle placed in NLE is an editable clip. Open its node graph to see the result against the programme, or open Audio to move the cue driving its effect. Returning to NLE restores the selected placement. Focus selected layers narrows the rows in NLE and Audio while keeping the programme picture and mix.

Precompose a bumper or drag that bumper from Project and NLE offers the same clip edits.
Shorten one use, split it, or open either piece at the frame it shows. Editing the
shared composition updates both uses. A saved Precomp layer can be opened or selected
in NLE without changing the document. Its first clip edit and any change to how the
placement is stored share one undo step.

A selection can cross the boundary of a shot used once. Start with **Make independent**
if other placements should keep the original contents. A forward, constant-speed shot
can have a different frame rate, frame size, position and uniform scale. The move
keeps supported matte, parent and fixed post-fader bus connections. Lumit checks the
mapping and connections before committing the edit.

## What changes when the editor needs more room

| What the editor wants | What Lumit should change |
| --- | --- |
| More precise tools for this edit | Reveal the relevant panel here or switch layout with the same selection, property, playhead and occurrence. For example, open the exact opacity curve already keyed in NLE. The two endpoints, their interpolation and handles belong to that property in both places. |
| To concentrate on a few things in a busy timeline | Focus the selected elements in place. The timeline can show just their rows and the Viewer can keep showing the finished picture. The full mix keeps playing. Include a way to see what else contributes and return to the previous view. This is a navigation action with zero project edits. |
| To give several elements a common output, reuse them or retime them together | Make a composition deliberately. It gains its own contents, time and uses. Show exactly what enters it, what stays in the parent and how their connections will work. |

This distinction matters even with no compositing involved. An editor refining a dialogue cut may want only the two speakers' waveforms on screen, with the picture visible and the music audible. They should be able to do that as freely as a compositor can concentrate on two layers. Hiding unrelated rows, isolating what is seen or heard, and changing project structure are three different choices. Give each its own gesture.

## Starting point before the NLE changes

The NLE timeline shows the open composition. A picture or sound track can be a Sequence layer containing many clips. NLE also shows native picture layers as individual bars. A clip has its own source range, placement, Retime and effects. Its source can be footage, a composition or a solid. NLE already has source In and Out, insert, overwrite, roll, slip, slide, linked sound, regions, multicam and commands to make a composition from one or several clips. [NLE manual](../web-docs/src/content/docs/use/cutting.mdx) · [Clip model](../crates/lumit-core/src/sequence.rs)

The divide is visible in a single command. **Insert title** normally makes a Text layer on its own row. Choosing a graphics template for that command places a clip instead. In both cases the editor wants to type words, keep them over two shots, trim the end and reuse the result. Today the choice of how the title was made determines what sits under the pointer. [Title insertion](../flutter_ui/lib/panels/cut_insert.dart) · [Graphics template placement](../flutter_ui/lib/panels/template_place.dart)

Lumit already defines a workspace as an arrangement of panels. A layer's effect list and its node view address the same stack. NLE, the Audio timeline and the Mixer already offer controls for the same bus sends. There are also genuine boundaries. A node graph composition currently refuses layer commands, and NLE's selection-to-composition path clears parent and matte references on the copied rows. The layer Precompose command documents a different treatment for external links, including hidden duplicates. Any unification has to cover those behaviours as well as arranging the panels. [Workspaces](../web-docs/src/content/docs/use/workspaces.mdx) · [Node graph compositions](../web-docs/src/content/docs/use/node-graphs.mdx) · [NLE composition commands](../crates/lumit-bridge/src/api/cut/fold.rs) · [Layer precomposition](../web-docs/src/content/docs/use/compositions.mdx) · [Mix routing](../web-docs/src/content/docs/use/mixing.mdx)

## Timeline and composition

**New composition** offers starter video and audio tracks and opens NLE when selected. Duration follows content by default with starter tracks and can be set independently. Project shows one composition identity. **Nest in new composition** creates a parent with a live placement.

A new timed media layer owns a Sequence from the first placement, including silent video and audio alone. The layer owns compositing and routing. The clip owns its source clock, links and clip effects. Having one clip never permits collapsing those two sets of properties into one.

Existing Footage layers, stills and unprobed sources can still have a direct source. Read their placement through the shared projection and commit changes through the row edit path. Opening a project, switching workspaces and changing selection must leave the document untouched. A file-level lookup may read the single source in either representation. Sampling time or replacing a source needs the actual placement, including its trim and Retime.

Opening another workspace carries the current selection and time. It never implicitly wraps a shot, converts a graph into layers, or writes a second copy of the edit. The editor chooses when several elements should become one source. A timeline starting preset is cheap to change later. A second project-item type with its own time, undo and export rules would put that decision into every future feature and every project file.

Two speakers can use the same lower third with different names. The editor changes each name in NLE. A designer opens the shared composition to change the entrance animation for both. One speaker can have a bespoke animation by making that placement independent. Lumit's existing graphics template controls already express the difference between the shared design and a value set on one placement. [Graphics templates](../web-docs/src/content/docs/use/graphics-templates.mdx)

### What owns an edit

| Target | What it owns | Example |
| --- | --- | --- |
| Source item | Shared contents and their native clock. A composition can contain layers, a node graph or a mix. | Animate a pyramid inside a bumper. Every use of that bumper plays the revised animation. |
| Placement | One use in a parent composition. It has a stable identity, a time range in the parent and a mapping to source time. It owns its trims, speed, fades, clip effects, gain and exposed control overrides. | Split the bumper and move the second half later. The two pieces open the same source at different frames. |
| Layer | A row in the parent. It owns its stack position, lock, visibility, layer effects, layer animation, matte and routing. A Sequence layer can hold many placements. | A blur applied to a picture layer affects each shot that passes through it. A blur applied to one clip travels with that clip. |
| Connection | A relation with named endpoints. Link membership relates placements, a matte or parent relates layers, and a send connects audio outputs. | Cutting linked picture and dialogue respects Linked. Moving a music clip leaves bus automation on its bus. |
| Workspace | A view of the document and its current editing target. Focus, zoom and panel arrangement are view state. | Opening Nodes on the bumper shows its graph. Returning to NLE restores the occurrence and programme time. |

The clip body selects a placement. A row header selects the layer. Opening a composition
selects its contents through the particular placement used to enter it. A command receives
that target explicitly. A clip selection must never silently widen to every clip on its
row. Naming the two boundaries also makes **Make independent** precise. It copies the
shared source for this placement while keeping its position and trim. When opening a shared
composition, show its name and how many placements use it.

A clip effect follows that occurrence through the cut. A layer effect processes the
assembled output of the row and keeps its keys in programme time. Both can be a
Gaussian blur with the same parameter names. The expanded timeline identifies the
clip by name and gives the layer its own effects heading. A command on a heading
uses that heading's owner. Selection commands use the selected clip, the pressed
member of a linked selection, the explicitly selected clips, or the selected layers.
Graph curves and Effect controls carry the same ownership through edits and Undo.

A picture and its recorded sound can share a placement. A manual link lets a
narration move with a shot while each keeps its own source. A group can move
several placements. Only the first relationship establishes which streams belong
together. Two independently placed recordings of the same file at the same time
stay independent.

When a picture effect listens to a specific audio clip, copying both clips points
the copied effect at the copied cue. Copying just the picture leaves the original
cue connected. Cutting both at the same point pairs each half with its own sound.
Each excerpt pasted from the transcript gets its own links, even when two excerpts
come from one take. A copy changes the identities of the members it owns and the
references between them. Names, text, media keys and references to other sources
keep their values.

### Names editors see

| Label | Where it leads |
| --- | --- |
| **Clip · Interview** | The selected clip's properties in NLE and Compositing. Each picture clip has **Transform** under its chevron, with **Position**, **Scale**, **Rotation** and **Anchor point**. Scale is linked by default. **Clip effects** holds the effects added to that clip. |
| **Layer · Picture 1** | Controls for the entire picture layer. Its **Layer effects** heading contains the layer's Transform and effects. Use the layer name to identify these controls when clip properties are also open. |
| **Open in Source** | The original footage in the Source view, on the frame used by the selected clip. |
| **Open composition** | The editable contents of the composition used by the selected clip. Changes inside apply to every use of that composition. |

Use **Clip** for a shot, title, sound or composition placed on a Sequence layer.
Reserve **placement** for the data model. Use **Speed** for the everyday adjustment
and keep **Retime** for the group that holds the speed curve and source-time mapping.
**Timeline** is what the editor creates to start a cut. **Composition** is what
they open to work on its contents. Both can be edited in any workspace.

NLE and Compositing use the same labels and property editors. In Compositing, expand a Sequence
layer to reach its clips. When switching layouts with a clip or keyframe selected,
keep its name, property and playhead position. Clicking a clip selects it. Its
chevron controls whether its properties are open.

### One set of NLE operations

NLE asks the engine for the placements in the open composition. Project drops, in-place
precomposition, nesting a selection, and reopening an older project can all produce a
placement of the same source. The hit test, selection, context menu, keyboard shortcuts,
drag preview and committed edit use the same clip identity and timing. A colour or the
command that created the placement cannot choose an editing path.

For each new source or entry point, establish three things before adding a gesture:

1. Identify the source, the placement and the owner of each editable property. Identify
   which other uses should change. A title's words may be a per-placement template control
   while its entrance animation lives in the shared design.
2. Use the existing placement edits for move, trim, split, ripple, copy and paste. Decide
   source-specific operations separately. A still has no recorded audio to detach. A
   camera controls how a scene is seen. Neither fact changes how an ordinary placed
   picture clip is selected or moved.
3. Exercise two creation paths against the same source and editing commands. Compare the
   surviving frames or samples, the source opened at the playhead, untouched siblings,
   undo and save/reopen. Opening a page, selecting and cancelling a preview must leave
   document history untouched. A refused edit must preserve the whole selection.

| Editing target | Behaviour across workspaces |
| --- | --- |
| Footage, solid or composition placed on a layer | In NLE, select and trim its occurrence. Audio reads the same sound placement. A source at its original speed keeps its clip identity when its first edit is undone. |
| Title, shape or template | Insert a title or rectangle in any layer composition and adjust this copy's controls. Text and paths drawn directly on a layer keep their original properties. Their bars support move, trim and split in NLE. |
| Picture with sound | Select the clip to detach its audio or select the header to detach the whole layer. NLE and Audio honour the same Linked switch. Layer gain, routing and automation survive moving or deleting the last clip. |
| Graph | Open a clip's graph effect to edit it against the programme in the current layout. Place the same graph from Project to give its output its own trim and effects. |
| Camera, light, null, adjustment or bus | A scene layer has a timing bar in NLE. An adjustment covers its span. A bus represents a mix destination across the programme. Its header selects the bus for routing and mix edits. |

NLE can split and trim footage with a Retime authored in Layers. Each piece keeps the
original curve and its handles. Picture and sound follow the same source time through
freezes and reversals. NLE and Compositing share the inline Retime row, the reveal keys and
the Graph view.

| Editor's action | Shared behaviour | What depends on the source or target |
| --- | --- | --- |
| Trim, split, move or ripple a placed shot, title, graphic or sound | Edit the selected placement in programme time. Carry clip effects, overrides and linked members according to the operation. Undo restores one edit. | Recorded media has finite source handles. A generator can supply more material. A stretch changes the mapping to source time. |
| Open the shot under the playhead | Enter through that occurrence and remember the way back. Splitting a use preserves its source identity on both pieces. | Open footage in Source, a composition in its contents, and a multicam shot in its angle view. |
| Open an effect in Nodes | Keep the surrounding picture and the identity of the selected effect. | The target can be a clip effect, a layer effect or a composition's own graph. Dropping a graph as a picture is a separate placement action. |
| Move a sound cue, then adjust the mix | Clip gain and clip automation follow the cue. Layer and bus automation keep their positions on the programme clock. | Link membership, routing, sends and sidechain inputs have explicit endpoints. Nesting must preserve them or identify the connection that prevents the edit. |
| Nest selected material | Replace exactly the selection with one live source at the same time and stack position. Keep the outer programme on screen unless the editor opens the child. | A layer selection can include its entire contents. A clip selection can include only part of that layer. |

### Keeping the same target across tools

Keep the current project edit, exact time, selection and undo history common to the workspaces. Let each layout remember useful view details such as mixer width, waveform zoom or expanded curve lanes. A timeline editor targeting a clip can ask for its effect nodes, a keyed property can open its curve, and a sound clip can reveal its mixer destination. When a panel cannot edit the selected object, retain that selection and offer the related target by name. Silently selecting the enclosing Sequence layer could turn a one-shot grade into a change to an entire programme.

Keep editing safeguards with the operation. Placing a clip in the programme stops at zero, even when the NLE timeline is docked beside the Mixer in a custom workspace. Offsetting a compositing layer can still put its animation before zero. Opening NLE on that composition should preserve the lead-in. Likewise, a layout can favour regions for cutting and leave the work area out of its toolbar. These choices keep each layout useful without rewriting someone else's work.

Some structures genuinely express different things. A branching graph can feed one image into three effects, and a sound bus can sum several speakers. An ordered row of clips cannot describe either topology by itself. In a layer edit, propose adding a node branch at the selected point in the effect stack. Keep the upstream picture feeding it and its output feeding the existing downstream effects. Clicking back into NLE leaves the branch editable. Lumit's Node graph effect already provides a layer-level insertion point. Extending this to the selected clip is a concrete prototype. [Node graph effect](../web-docs/src/content/docs/effects/utility/node-graph.mdx)

The reverse journey matters just as much. Someone who starts by building a node graph should be able to add dialogue at a time or cut to a second shot. The proposed first implementation would let them start an edit around the existing graph in one action. It would place the graph live at its original start, dimensions, rate and duration, and keep it available for editing. Creating that containing composition is a visible structural edit with one Undo. Opening NLE alone creates nothing. Test this path before considering any change to the stored graph and layer composition types.

### One edit across NLE, Compositing, Nodes and Audio

NLE presents Video and Audio tracks. In Compositing, the same tracks appear in the layer
stack, with their clips available inside them. A clip has the same trim, speed,
effects and curves in either view. Its effects and keys travel with it when moved
to another track. The layer's own effects, automation and routing stay with the
layer. A track with zero clips shows an empty lane and remains a drop target.

NLE shows the picture stack above the divider and sound below it. Authored layers have
compact timing rows at their real position in the picture stack. The Mixer owns bus
controls. Inserting a solid from NLE creates its Project asset and adds a clip in one undo step. A free,
targeted Video track can hold a solid, title, shape or adjustment just as it holds
footage or a composition.

An inline graphics property is addressed by the selected placement and the authored
property inside it. The Viewer, the inline rows and the graph editor resolve that
address to the same layer. Graph keys displayed on the programme clock map back to
authored time on commit. A shared private graphics source receives its own copy on
the first committed edit to a placement, in the same undo step. A retimed placement
can be opened to edit its curves on the source clock.

Timeline reveal commands resolve the selection first, then use the same property
rows and reveal rules for layers and authored clip content. An open reveal updates
with the document. Effect point handles retain the selected effect's layer or clip
address through preview and commit. Puppet and other Viewer tools use the selected
artwork's frame and write through its placement, including when a split shares the
source with another clip.

Opening a layer composition from its programme takes you to the editorial frame that
placement shows. Switch to Compositing to add layers or animate them, then use NLE to move and
trim those same layers. Each edit keeps the enclosing placement's source and span.
Returning to the programme restores the playhead and the selected placement.

An adjustment clip is a timed item on a Video track. During its span it processes
the composited picture below that track. A title above it stays outside the
adjustment. Drag the adjustment above the title and the preview shows the new
result. On that same Video track, a title or a shot can occupy another span.
In Compositing, the adjustment opens from the same clip and exposes the same effects
and curves. In Nodes, its graph gets the live **Picture below** input and the
Viewer keeps showing the programme. A node effect on a footage clip instead
gets the picture at its insertion point in that clip's effect stack.

Compositing and Colour should open on the same selected clip or layer. Audio
opens on the linked sound clip when the picture selection has one, retaining
the picture selection for the return to NLE. Clip gain, fades and timing
follow that sound clip. Track faders and bus automation stay with the mix.
The display can use frames or samples while all panels address the same
underlying times.

Existing compositions open with their authored layers and connections intact.
A camera, light or null stays available through the scene controls, which can
be opened from NLE. A 3D scene can be placed as a clip and opened at the source
frame used there. **Open composition** works on that shared scene. **Clip
effects** works on the selected use.

Verify the workflow with a shot, a title, an adjustment clip and linked sound.
Move the adjustment across the title's layer and compare the picture, then trim
and split it. Edit one of its keys in Compositing and refine its input in Nodes while
viewing the same frame. Adjust a linked audio fade and return to NLE. Check that
the same items and keys are selected on return, the preview and mix agree across
pages, and Undo steps through the edits in order. Layout changes produce zero
document edits.

### Retime across workspaces

The engine stores the same keyframable property for a clip and for a Footage or Precomp
layer. Select the clip or the layer and use the same **Retime** controls in either
timeline. A Footage or Precomp layer has its own source, so it can be retimed. A
Sequence layer holds multiple independently placed sources. To retime the assembled
sequence as one output, place that output as a composition and retime that placement.
Picking the Sequence layer header never applies a Retime edit to its clips.

A layer's chevron opens its own properties. A clip's chevron opens that clip's properties.
In Compositing, **Clips** turns a Sequence layer's overview into the editable clip strip on the
same row. Closing the strip hides its clip controls together. Selecting another item does
not expand or close the folds.

| Editor's action | Shared behaviour |
| --- | --- |
| Enable Retime | Enable it on the named clip or layer. Playback and duration stay as they were. An item without Retime retains normal playback and takes no timeline space for timing controls. |
| Show or edit Retime keyframes | The existing property reveal opens a **Retime** row under the selected object's properties. Use the same keyframe controls for clips and layers, including **U** for animated properties and the action to open the selected property in Graph. |
| Shape a curve | Graph opens the selected Retime curve. **Value** shows which source time is playing. **Speed** shows the rate in per cent. The on-timeline speed envelope is an optional presentation of that same curve in either timeline. Turning it on or off preserves the curve and selection. |
| Set speed or stretch | **Set speed** changes source timing inside the existing span. **Stretch** explicitly changes the duration and respects the existing edge, ripple and collision rules. Use those meanings for both targets. A command that invokes Stretch today keeps its duration-changing behaviour during the transition. |
| Open the speed graph | **Speed graph** opens the same curve for the same selected item and at the same programme frame, in either timeline. Opening a workspace, opening Graph or revealing properties adds no document history. |

Resolve the exact clip or layer once for the inspector, menus, property rows, Graph and
preview. Reuse the existing property and Graph editors. Convert between programme time
on screen and the target's local time at the read and write boundary. Use the existing
bridge operations for those two targets, with the same preview, commit and Undo behaviour.
A Footage or Precomp layer shown as a bar in NLE should address its existing layer Retime
even when it looks like a clip. A real editorial edit can change the stored representation
as part of its existing undoable operation. Showing or editing Retime does not require
converting the project or maintaining a second curve.

Verify the whole round trip. Ramp a linked shot in Compositing, including a freeze and a reverse
section. Switch to NLE, reveal its matching keyframes, trim and split it, and adjust one
piece in Graph. Compare the source frames and linked audio on both sides of the cut.
Return to Compositing, open its speed graph, then undo and reopen. Check both a Sequence clip and
a Footage or Precomp layer shown in NLE. The unedited piece and other uses of the same
source keep their original timing. Switching views preserves the selected target, curve
and playhead, and leaves history untouched.

## An everyday edit in NLE

1. Cut an interview on the first picture track. Bring the incoming speaker's sound in early. Put a still over the cut and drag its corners in the Viewer to frame it. The still covers the picture while the dialogue continues underneath.
2. Select a region spanning the cut, add a title and type in the Viewer. The region supplies its initial duration. With just the playhead, use the existing short title duration. Place the title on a compatible targeted picture track if the span is free. If it is occupied, preview an overlay on the nearest free track above it, creating one if needed. Deliberate insert and overwrite edits retain their own placement rules.
3. Add a rectangle behind the words on a track between the title and footage. Drag its bounds, set its fill, and fade it in. Selecting the rectangle shows geometry and fill. Selecting its track header shows what affects the whole track. When the still or footage sits under the rectangle, selecting that underlying clip in the timeline makes its own Viewer handles available.
4. Roll the interview cut under the title. The words keep their original interval. A group can move the title and rectangle together. Keeping a graphic attached to a particular shot as it moves is a separate, explicit relationship. A graphic that simply overlaps a shot acquires no such relationship. Speech captions keep their existing relationship to the speech.
5. Duplicate the ordinary title and change the words in the copy. The first title keeps its text. Split a title during an animation and both halves initially play exactly as before the split. These are editing operations the user can perform without knowing how a title is stored.

NLE needs direct access to text, simple shapes, stills, framing, crop, opacity, fades, clip effects, keyframes for common properties and audio gain. The Viewer manipulates the timeline selection and the adjacent controls show its editable properties. Use the existing text, shape, transform and effect editors underneath. Advanced path animation, expressions, matte construction and node wiring can open at the selected element when needed. A camera, light or bus keeps its own editing rules.

## Editing a full programme

**Choose a shot.** Open footage in the source view, mark a range, and send picture and sound together or separately to explicit destinations. The source marks belong to the footage. The region belongs to the NLE timeline. With a marked source and a timeline playhead, Insert and Overwrite have all the information they need. With both ranges marked and different lengths, Fit to fill is an explicit choice to change speed. Match frame should recover the original source frame even late in a long edit.

**Change the cut.** Track targeting answers where new material lands. Ripple participation answers which later material moves to keep sync. These are separate decisions. For example, an editor can target picture only for a cutaway, keep dialogue in sync on a later insert and hold a music cue at an absolute time. Start from Lumit's existing unlocked-track ripple behaviour. Give the editor a visible way to exclude the music from ripple while still adjusting its gain. A roll preview should show the outgoing and incoming frames together. Scrubbing and trimming take priority over background analysis.

**Finish and deliver.** Keep clip gain, track levels, metering and fades available while watching the programme. Regions serve looping, editing and range export in NLE. Offer an end that follows the last contributing picture or sound, and an authored end for black, silence or effect tails. An editable timeline preset could default to the former. Opening another workspace preserves that choice. Show the effective export range before writing the file so that a late music fade or a deliberately held final frame survives delivery.

## Sound throughout the edit

Give Audio as much authority to start and change an edit as NLE. For example, lay out speech, room tone and music in Audio, align an impact to a syllable, then open NLE and place the picture against that impact. Preserve the exact sound position when a picture tool displays the nearest frame. In the reverse direction, a J-cut and its linked picture arrive in Audio with the same offset, fades, clip gain and selected occurrence. Opening the Mixer on the dialogue track should put its fader, effects and destination in reach from either layout. [Audio workspace](../web-docs/src/content/docs/panels/audio.mdx)

The clip owns its trim, fades and gain. The sound layer or bus owns its effects and fader automation at that point in the mix. An editor can move an impact with a graphic while a music fade stays at a particular programme time. Carry the first relationship explicitly and leave the second on the music layer. A ripple preview should show what happens to affected sound and automation before the edit is committed. A layout change during playback continues the same transport and mix. Writing automation is an explicit editing gesture with a single undo entry for the pass. [Mixing and automation](../web-docs/src/content/docs/use/mixing.mdx)

When focusing on or opening a nested shot from the programme, keep monitoring the programme by default. Give the editor an explicit way to audition the selected sound or the child mix alone. Programme monitoring includes parent dialogue processing, room sends, music ducking and effect tails. It uses the parent mix once. A visual driven from dialogue should read the named dialogue signal, including its chosen processing point. Changing the monitoring view must leave both the driver and the export unchanged. Lumit's Audio level driver already recognises a clip, layer or composition as a source. [Audio level](../web-docs/src/content/docs/effects/drivers/audio-level.mdx)

## Opening a shot for compositing

**Edit this clip** opens the selected placement's properties or effect stack. Moving to a specialised workspace keeps that scope visible. **Open composition** enters an existing shared source. **New composition from selection** deliberately changes the timeline structure. Keep those three intentions distinguishable. Use the existing composition commands as the starting point. [NLE composition commands](../crates/lumit-bridge/src/api/cut/fold.rs) · [Layer effects and node graphs](../web-docs/src/content/docs/use/nodes.mdx)

For example, select the rectangle and the title and make a composition. The dialogue, still and interview remain in the parent edit. Inside the new composition, offer the isolated output and a view of that output in the parent at the chosen occurrence. The parent picture behind the graphic is viewing context. It must not become an input that gets composited a second time. Return to NLE at the same occurrence, frame, selection and timeline zoom. A group remains the lighter choice when the only intention is to move elements together.

The round trip has three acceptance conditions.

- **Picture and sound survive the operation.** Compare frames and audio across both boundaries, including transparency, layer order, clip and layer effects, dissolves and split audio edits. A matte outside the selection or an unselected layer between two selected layers can make a single replacement change the picture. Identify the specific dependency and offer a valid selection, or leave the edit intact. Keep audio routed and heard exactly once.
- **Time is unambiguous.** Enter at the source time corresponding to the chosen parent frame, including a slip, reverse, freeze or different frame rate. Retain the parent occurrence on return because several parent frames can show the same source frame. Keep available footage handles for subsequent trims. Changing a shared source's duration preserves the existing placements and neighbouring edits. Extending an individual placement is an editorial action.
- **Changes are reversible.** Making a composition or making a placement independent is one project undo step. Saving, reopening and recovery preserve the links, the per-placement values and the edit.

### Moving one element in either direction

An editor may discover halfway through that a logo outside a nested shot belongs inside it, or that a title inside should span the next cut. Provide **Move into composition** and **Move to parent** for the selected element and current occurrence. Keep both scopes accessible while choosing the destination. Moving the title out must work with the remaining contents still nested. Copying should be a separate, intentional action.

A logo at 22 seconds moves to 2 seconds inside a shot that starts at 20 seconds
and plays from its beginning. At 200% it moves to 4 seconds inside the shot.
A source trim offsets both answers by the start of the trimmed source. Map time
before snapping anything to the destination frame grid. Curves, tangents, layer
markers, fades and sound offsets must still line up when the logo moves back.

The move requires one use, a selection inside its visible interval and a reversible
mapping. A fixed translation and positive uniform scale can be applied to the
outside of a moved stack. A freeze or a repeated passage can assign several
programme times to one source frame. An expression can depend on the clock of the
enclosing composition. Leave the existing edit intact where the mapping or a live
connection cannot be preserved. The table describes the longer-term behaviour
for more complex cases.

| What the move crosses | Proposed behaviour |
| --- | --- |
| A live matte, expression, audio driver, send or ducking source | Keep the relationship live. Where necessary, expose a named input or output on the composition and connect this use to the original source or bus. Surface any required connection for the editor. A shot heard through two parent buses must retain both paths, their levels and their positions relative to the faders. |
| A composition used more than once | Show the affected uses. Offer to make the current placement independent before a move that should apply only here. Moving one title into one parent must not remove it from another edit by surprise. |
| A freeze, repeated time, or a spatial or mixing operation that cannot be separated | Show the exact ambiguity. An animated title can have two different positions on two parent frames that map to the same frozen child frame. Keep the title live at its original scope and continue editing it in context. A move requiring a changed result needs an explicit choice. |

Use the same engine operation from the NLE, Compositing and Audio timelines, with an undo entry for the entire transfer. Before committing, check the timing map, compositing order and sound connections affected by the move. Compare actual frames and samples in the regression fixtures. A cancelled or unsupported move leaves the editable project intact. An editor who only needs easier access to the title can always focus it in place.

## Implementation and review order

| Stage | Work | Evidence before moving on |
| --- | --- | --- |
| 1. Prove an idea can outgrow its first layout | Use one short edit. Type and key a title in NLE, refine the same curve and add a node branch in context. Start the sound edit in Audio, switch to NLE for picture, then return to the same mix. Also start with the graph and add an edit around it. | Workspace changes produce zero document edits. The existing keys and interpolation remain editable. Returning selects the same occurrence. At 48 kHz, place a transient 240 samples after a picture frame boundary. Its exported position stays 5 ms after that boundary through every layout change. |
| 2. Complete one ordinary edit | Prototype the interview, still, rectangle and two titles above. Compare a native graphics source with a lightweight internal composition for independently editable titles and shapes. Reuse Lumit's text and shape evaluation in both. | Finish the example from import to export in NLE. Duplicate and edit a title independently. Open an existing project with native Text and Shape layers and verify its original picture, timing and layer identities. |
| 3. Make timing predictable | Exercise source marks, picture and sound targeting, insert and overwrite, ripple cut and paste, roll, slip, slide, linked sound and track locks against the new content. Define which tracks participate in each operation. Show the resulting edit during a drag. | Cut a dialogue exchange with a J-cut and continuous music. Compare drag and keyboard results. Undo restores timing, selection and playhead. A locked track or invalid destination cannot cause a partial edit. |
| 4. Move material across a real boundary | Nest a graphic and its cue, move a logo in and the title back out, retain a live external matte and a parent bus send. Repeat on a reused child and a retimed occurrence. | Check the editable generators, keys and curves, the rendered frames and the exported audio including the reverb tail. Use a deterministic mix and compare samples. Check other uses, undo and reopen. A frozen child reports the ambiguous mapping and preserves the edit. |
| 5. Qualify a full programme | Exercise captions, multicam, graphics, dialogue and music mixing, media relinking, recovery and range and full exports together. Test long edits throughout development and repeat on the integrated build. | Reopen a multihour edit with thousands of cuts, scrub to a distant uncached frame, trim, ripple and play across a nested shot. Measure warm and cold paths separately. Verify export, audio sync and recovery with mixed source sizes and rates. |

An authored graphic on a Sequence layer uses a private composition so that the
tool, property rows, overlay and nodes edit the native layer. The first edit to a
shared graphic makes the selected use independent in the same undo step. An
explicit composition from Project stays shared until the editor chooses otherwise.
Ordinary footage cuts create no extra compositions. Check file size, evaluation
cost, project navigation and recovery with both repeated graphics and a long
timeline. [Sequence layers](../web-docs/src/content/docs/use/sequence-layers.mdx) · [Project glossary](01-GLOSSARY.md)

Use the existing long-edit budgets as targets on their reference hardware. They include 16 ms to commit and journal a trim or ripple delete, 8 ms for the engine side of the NLE read model, and a first scrub preview within 50 ms on desktop or 100 ms on laptop. Record time to the exact requested frame separately. A title edit should invalidate its affected output and uses. It should leave unrelated media's waveform and colour strip reusable. These are acceptance targets for the proposed work. [Performance rules](13-PERFORMANCE-RULES.md)

## What to borrow

Premiere gives an editor a clear gesture for replacing a selection with a live After Effects composition. Resolve makes the surrounding edit accessible while working in Fusion. VEGAS puts fades, gain and opacity directly on the item being edited. For Lumit these suggest purposeful nesting, a way back to the exact shot, and ordinary editorial controls within reach on the timeline. [Adobe Dynamic Link](https://helpx.adobe.com/premiere/desktop/use-premiere-with-other-apps/working-with-other-adobe-applications/replace-clips-with-a-dynamically-linked-after-effects-composition.html) · [DaVinci Resolve Fusion](https://www.blackmagicdesign.com/products/davinciresolve/fusion) · [VEGAS timeline editing](https://help.magix-hub.com/video/vegas/21/en/content/topics/events_intro.htm)
