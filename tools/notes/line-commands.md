# New in this line: stretching, operators, event curves, relative curves, automation clips, touch and pen

Written from the merged program itself: names, keys and texts are those of its command list.
Every command is also in the command list (`Ctrl+K`) and can be given another key.
A key counts only in the place that its part names. A field that text is typed into, and the
computer-keyboard piano (letters, `;` and `'`), come first.

## 0. Keys that moved in the merge

| Command | Key on its branch | Key now | Why |
|---|---|---|---|
| Next / previous condition of events | `Alt+W`, `Alt+Shift+W` | `Ctrl+Alt+E`, `Ctrl+Alt+Shift+E` | `Alt+W` makes a wavetable from a clip on the main line |
| Longer / shorter pattern of passes | `Alt+B`, `Alt+Shift+B` | `Ctrl+Alt+B`, `Ctrl+Alt+Shift+B` | `Alt+Shift+B` is taken on the main line |
| Repeats grow louder / fade | `Alt+U`, `Alt+Shift+U` | `Ctrl+Alt+S`, `Ctrl+Alt+Shift+S` | `Alt+Shift+U` is taken on the main line |
| Write out operators | `Ctrl+Shift+W` | `Ctrl+Alt+O` | taken on the main line |
| Write out operators in the marked time | `Ctrl+Shift+Q` | `Ctrl+Alt+Shift+O` | taken on the main line |
| Remove event curve | `Ctrl+Delete`, `Ctrl+Backspace` | `Shift+Delete`, `Shift+Backspace` | `Ctrl+Delete` deletes a track. `Shift+Delete` also removes a lane |
| Loop event curve | `L` | `O` | `L` switches the loop of the song |
| Event curves over repeats | `R` | `T` | `R` records |
| Make this curve relative | `R` | `Shift+F` | `R` records, also from a lane. It is beside Flatten, `F` |

While a lane that shows automation clips has the keys, these keys of the song mean something else
there, and the key list says so: `G` (snapping) makes a clip or points, `P` (loop marked time) turns
the lane to points or clips, `F` (fit the arrangement) flattens, `R` (record) loops a clip.

## 1. Stretching (branch fleet/tc-r22-stretch)


### What it is

Four modes were there: Stretch, Raw, Slice and Grain. Five are new. Each can be chosen for a clip,
for single events in it, and for whatever is selected.

| Mode | For | Settings that it has |
|---|---|---|
| Stretch | Most material. Keeps attacks | Formants, Formant shift, Sensitivity |
| Raw | Pitch follows the speed, as on tape | none |
| Slice | Drums. Moves slices unstretched | Gaps, Fade, Sensitivity |
| Grain | One voice, as in earlier projects | none |
| **Mix** | Songs and chords. The most work to render | Formants, Formant shift, Sensitivity |
| **Voice** | One voice or line. Its formants stay | Formant shift, Sensitivity |
| **Light** | Many clips at once. Quick to render | Sensitivity |
| **Cycle** | An effect that loops a short window | Cycle, Tuned to, Crossfade, With pitch, Sensitivity |
| **Hits** | Drums. Slices with tails and gates | Tail, Kept, Fade, Sensitivity |

### Settings

- **Formants**: stay in place, or move with the pitch.
- **Formant shift**: moves formants by themselves, up to 12 semitones either way.
- **Gaps** (Slice): silence, or the end of the slice looped or played back and forth.
- **Cycle**: length of the window, 1 to 500 ms. **Tuned to**: a note in place of a length, or off.
- **Crossfade** (Cycle): 1 to 100 % of the window. **With pitch**: a higher pitch has a shorter window.
- **Tail** (Hits): fade out, hold, loop, or back and forth. **Kept**: 5 to 100 % of each slice before its tail.
- **Fade**: how long the end of a slice fades. **Sensitivity**: how weak an attack may be and still stay in place.
- **New clips**: the mode of this project for clips that were never stretched.

### Pages and controls

- Page **Stretch** beside the audio of a clip, and the tab **Stretch** beside the events: all modes with what they
  suit, and only the settings of the mode in use. The button with three lines next to **Mode** opens it as well.
- Rows **Stretch** in the inspector: Mode and the settings of that mode, for the chosen events or the clip. A typed
  amount is set for all of them, and `Ctrl+Enter` adds it to each.
- The title of a clip names its mode, or says "Several modes".
- **Stretching N %** in the title: the audio is worked out in the background. The clip plays as before until then
  and fades to the new sound. Exports and bounces wait for it. `Esc` stops an export that waits.
- A curve cannot move a stretch setting, because stretching is worked out before it plays. The program says so and names
  the event's own pitch and formant curves, which do work in the modes that have pitch and formants.


### Stretch modes

- **Stretch modes and settings** — no key (command list). Open the page with every stretch mode beside the clip and give it the keys, or give them back.

### Stretch page

- **Next row** — `Down`. Mark the row below.
- **Previous row** — `Up`. Mark the row above.
- **Raise marked setting** — `Right`. Raise the setting on the marked row, or take the next choice.
- **Lower marked setting** — `Left`. Lower the setting on the marked row, or go back one choice.
- **Use marked row** — `Enter`, `Keypad Enter`. Stretch in the marked mode, or raise the marked setting.
- **Close stretch page** — `Esc`. Show the values of the clip again.

### Modes and settings, from the page or the command list

- **Set all selected to Stretch** — no key (command list). Most material. Keeps attacks.
- **Set all selected to Raw** — no key (command list). Speed changes the pitch, as on tape.
- **Set all selected to Slice** — no key (command list). Drums. Moves slices unstretched.
- **Set all selected to Grain** — no key (command list). One voice, as in earlier projects.
- **Set all selected to Mix** — no key (command list). Songs and chords. Slow to render.
- **Set all selected to Voice** — no key (command list). One voice or line. Formants stay.
- **Set all selected to Light** — no key (command list). Many clips at once. Quick to render.
- **Set all selected to Cycle** — no key (command list). An effect. Loops a short window.
- **Set all selected to Hits** — no key (command list). Drums. Slices with tails and gates.
- **Stretch: formants** — no key (command list). Whether formants stay in place or move when the pitch changes.
- **Stretch: formants, back** — no key (command list). Whether formants stay in place or move when the pitch changes.
- **Stretch: formants up** — no key (command list). Move the formants by themselves, in semitones.
- **Stretch: formants down** — no key (command list). Move the formants by themselves, in semitones.
- **Stretch: gaps** — no key (command list). What fills the time after a slice that has become too short.
- **Stretch: gaps, back** — no key (command list). What fills the time after a slice that has become too short.
- **Stretch: longer cycle** — no key (command list). Length of the window that repeats, in milliseconds.
- **Stretch: shorter cycle** — no key (command list). Length of the window that repeats, in milliseconds.
- **Stretch: cycle note up** — no key (command list). The note that the repeating window hums, in place of a length.
- **Stretch: cycle note down** — no key (command list). The note that the repeating window hums, in place of a length.
- **Stretch: more cycle crossfade** — no key (command list). How much of the window is crossfaded with the next.
- **Stretch: less cycle crossfade** — no key (command list). How much of the window is crossfaded with the next.
- **Stretch: cycle with pitch** — no key (command list). Whether the window gets shorter as the pitch goes up.
- **Stretch: cycle with pitch, back** — no key (command list). Whether the window gets shorter as the pitch goes up.
- **Stretch: tail of slices** — no key (command list). What a slice does after the part that is kept.
- **Stretch: tail of slices, back** — no key (command list). What a slice does after the part that is kept.
- **Stretch: keep more of slices** — no key (command list). How much of every slice plays before its tail begins.
- **Stretch: keep less of slices** — no key (command list). How much of every slice plays before its tail begins.
- **Stretch: longer slice fade** — no key (command list). How long the end of a slice takes to fade out.
- **Stretch: shorter slice fade** — no key (command list). How long the end of a slice takes to fade out.
- **Stretch: more sensitive** — no key (command list). How weak an attack may be and still be kept in place.
- **Stretch: less sensitive** — no key (command list). How weak an attack may be and still be kept in place.
- **Next stretch mode for new clips** — no key (command list). The mode of clips in this project that were never stretched.
- **Previous stretch mode for new clips** — no key (command list). The mode of clips in this project that were never stretched.

## 2. Operators and event curves (branch fleet/tc-r22-eventops)


### What it is

- **Operators** decide whether an audio event plays, and how often: the rules are those of operators on notes.
- **Event curves** are carried by a note or an audio event. Each moves one setting of its own track while that note or
  event sounds, on top of the knob, automation and other modulation. A track moves up to 64 settings this way.

### Page "Operators" beside the events

- **Chance**: 0 to 100 %. **Plays**: always, first, not first, in fills, not in fills, after one that played, after one that did not.
- **Fills**: when the project plays fills: off, on, or the last bar of 2, 4, 8 or 16.
- **Passes** and **Pass 1** to **Pass 8**: a pattern of loop passes, and in which of them the event plays.
- **Repeats**: how often it starts in its length. **Rate**: a steady rate in place of a number.
- **Speed up**: repeats bunch up at the end, or below zero at the start. **Louder**: repeats rise, or below zero fade.
- **On slices**: slices get a chance of 75, 50 or 25 %, or 2, 3 or 4 repeats, when they are cut.
- **Remove**, **New seed**, **Write out**, **Keys**.
- The same values are rows under **Events** in the inspector. `Ctrl+Enter` in a field adds the amount to each chosen event.
- Signs on an event: a glass as full as the event is likely, a diamond for a condition (empty for "not"), a dot for every
  pass that is bright where the event plays, and bars that come closer and grow as the repeats do.
  Its name says it in words, such as "x4", "every 1/32" or "80%, Not first".

### Page "Curves" beside the events, and "Settings" left of the piano roll

- Chips for every setting that the chosen notes or events move. **Add** opens a list with a search field, **Move a control**
  takes the control that is moved next.
- **Amount**: how far the curve moves its setting. Below zero it works upside down. **Length**, **Time** (beats or
  seconds), **At its end** (holds or loops), **Repeats** (restart, or go on over the repeats).
- **Curve**: rise, fall, hill, dip, pulse, wave or flat. **Shape** and **Bend** of the way behind the chosen points. **Point**: its value.
- **Add point**, **Same on all**, **Copy**, **Paste**, **Remove**, **Remove all**, **Keys**.
- With the pointer: a click adds a point, a drag moves it, a right-click removes it. `Ctrl` draws, `Shift` marks, `Alt` bends.
- With several clips in the piano roll the curves are those of the chosen notes in the active layer. Chosen notes in other
  unlocked layers go along, in one undo step. Locked and hidden ones stay as they are.
- A note or event with curves has a small zigzag. The ring of a control shows what curves of events do to it apart from automation.


### Notes and events: curves

- **Event curves** — no key (command list). Show the curves that notes or events carry for settings, and give them the keys.

### Events: curves for settings

- **Curves of events for settings** — `Alt+K`. Show what the chosen events move on their track, and give these curves the keys.

### Event curves: which one

- **Add event curve** — `A`, `Enter`, `Keypad Enter`. Choose any setting of the track for the selected notes or events from a list.
- **Event curve for the control you move** — `M`. The next control of the track that is moved, on any page, gets a curve.
- **Next event curve** — `Page Down`. Show the curve for the next setting.
- **Previous event curve** — `Page Up`. Show the curve for the setting before.
- **Remove event curve** — `Shift+Delete`, `Shift+Backspace` *(on its branch: `Ctrl+Delete`, `Ctrl+Backspace`)*. Take the curve for this setting from the selected notes or events.
- **Remove all event curves** — `Ctrl+Shift+Delete`. Take every curve from the selected notes or events.
- **Same event curve on all selected** — `E`. Give this curve to every selected note or event.
- **Copy event curves** — `Ctrl+C`. Copy all curves of the first selected note or event.
- **Paste event curves** — `Ctrl+V`. Give the copied curves to every selected note or event, in place of theirs.
- **Leave event curves** — `Esc`. Cancel, choose no point, or give the keys back to the notes or events.
- **Event curve keys** — `H`. Show or hide the list of keys for event curves.

### Event curves: points

- **Next point of event curve** — `Right`. Choose the next point.
- **Previous point of event curve** — `Left`. Choose the point before.
- **Choose next curve point too** — `Shift+Right`. Keep the chosen points and add the next one.
- **Choose previous curve point too** — `Shift+Left`. Keep the chosen points and add the one before.
- **Choose all points of event curve** — `Ctrl+A`. Choose every point of this curve.
- **Add point to event curve** — `N`. Add a point halfway to the next one, without changing the curve.
- **Remove points of event curve** — `Delete`, `Backspace`. Delete the chosen points.
- **Raise points of event curve** — `Up`. Raise the chosen points by a hundredth.
- **Lower points of event curve** — `Down`. Lower the chosen points by a hundredth.
- **Raise curve points slightly** — `Shift+Up`. Raise the chosen points by a thousandth.
- **Lower curve points slightly** — `Shift+Down`. Lower the chosen points by a thousandth.
- **Move curve points later** — `Ctrl+Right`. Move the chosen points later by the grid, or by 10 ms.
- **Move curve points earlier** — `Ctrl+Left`. Move the chosen points earlier by the grid, or by 10 ms.
- **Move curve points slightly later** — `Ctrl+Shift+Right`. Move the chosen points a little later.
- **Move curve points slightly earlier** — `Ctrl+Shift+Left`. Move the chosen points a little earlier.
- **Shape of event curve** — `S`. Line, hold, curve or S-shape behind the chosen points, or all of them.
- **Previous shape of event curve** — `Shift+S`. Go through the shapes the other way.
- **Bend event curve** — `Alt+Up`. Bend the way behind the chosen points.
- **Bend event curve the other way** — `Alt+Down`. Bend the way behind the chosen points the other way.

### Event curves: the whole curve

- **Ready-made event curve** — `F`. Rise, fall, hill, dip, pulse, wave or flat, in place of the points.
- **Previous ready-made event curve** — `Shift+F`. Go through the ready-made curves the other way.
- **More of event curve** — `Ctrl+Up`. Let the curve move its setting 5% of the range further.
- **Less of event curve** — `Ctrl+Down`. Move the setting less. Below zero the curve works upside down.
- **Slightly more of event curve** — `Ctrl+Shift+Up`. Let the curve move its setting 1% further.
- **Slightly less of event curve** — `Ctrl+Shift+Down`. Move the setting 1% less.
- **Longer event curve** — `Alt+Right`. Let the curve end later, by the grid or by 10 ms.
- **Shorter event curve** — `Alt+Left`. Let the curve end earlier. Points behind its end are cut off.
- **Slightly longer event curve** — `Alt+Shift+Right`. Let the curve end a fifth of a step later.
- **Slightly shorter event curve** — `Alt+Shift+Left`. Let the curve end a fifth of a step earlier.
- **Event curve in beats or seconds** — `C`. Beats follow the tempo, seconds do not.
- **Loop event curve** — `O` *(on its branch: `L`)*. Start over at the end of the curve, or hold its last value.
- **Event curves over repeats** — `T` *(on its branch: `R`)*. Repeats of a note or event start its curves over, or go on in them.

### Arrangement: events in clips

- **Write out operators in marked time** — no key (command list). Make plain events of what the operators play in the marked stretch, on the chosen tracks.

### Events: chance and repeats

- **Next page beside the events** — `/`, `Keypad /`. Show the values of the chosen events, their operators, or what they move on the track.
- **Events play more often** — `Alt+L`. Raise the chance of the chosen events by a tenth.
- **Events play less often** — `Alt+Shift+L`. Lower the chance of the chosen events by a tenth.
- **Next condition of events** — `Ctrl+Alt+E` *(on its branch: `Alt+W`)*. Always, first pass or not, on fills or not, or by whether the event before played.
- **Previous condition of events** — `Ctrl+Alt+Shift+E` *(on its branch: `Alt+Shift+W`)*. Go through the conditions the other way.
- **Longer pattern of passes** — `Ctrl+Alt+B` *(on its branch: `Alt+B`)*. Raise the number of loop passes after which the pattern of the chosen events begins again.
- **Shorter pattern of passes** — `Ctrl+Alt+Shift+B` *(on its branch: `Alt+Shift+B`)*. Lower the number of loop passes in the pattern of the chosen events.
- **Next pass of the pattern** — `Alt+Z`. Mark the next of the eight loop passes for the switch.
- **Switch the marked pass** — `Alt+Shift+Z`. Let the chosen events play in the marked pass, or rest.
- **More repeats of events** — `Alt+R`. Start the chosen events once more inside their length.
- **Fewer repeats of events** — `Alt+Shift+R`. Start the chosen events once less inside their length.
- **Longer steps between repeats** — `Alt+G`. Start the chosen events again at a steady rate, and take the next longer one.
- **Shorter steps between repeats** — `Alt+Shift+G`. Take the next shorter rate, down to a number of repeats.
- **Repeats speed up** — `Alt+S`. Bunch the repeats towards the end of the event.
- **Repeats slow down** — `Alt+Shift+S`. Bunch the repeats towards the start of the event.
- **Repeats grow louder** — `Ctrl+Alt+S` *(on its branch: `Alt+U`)*. Let the level of the repeats rise, or fall less.
- **Repeats fade** — `Ctrl+Alt+Shift+S` *(on its branch: `Alt+Shift+U`)*. Let the level of the repeats fall, or rise less.
- **Remove operators of events** — `Ctrl+Shift+O`. The chosen events play once in every pass again.
- **New seed for clip** — `Ctrl+Shift+N`. Let the random choices of this clip fall another way.
- **Write out operators** — `Ctrl+Alt+O` *(on its branch: `Ctrl+Shift+W`)*. Make plain events of all that the operators of this clip play, so that it can be kept and changed.
- **Write out operators in the marked time** — `Ctrl+Alt+Shift+O` *(on its branch: `Ctrl+Shift+Q`)*. Make plain events of what the operators play in the marked stretch only. The rest stays as it is.
- **Operators for slices** — `Ctrl+Shift+I`. Choose a chance or a number of repeats that slices get when they are cut.
- **Fills of the project** — `Ctrl+Shift+Y`. Choose when the project plays fills, for conditions of notes and events.

## 3. Relative curves and automation clips (branch fleet/tc-r22-relauto)


### What it is

- A setting has up to three curves. **=** is the value itself. **±** (offset) moves it up and down: the middle changes
  nothing. **×** (scale) takes it towards its zero: the top changes nothing. They count in the order =, ×, ±, then the
  sum is kept within the range, and modulation, event curves among it, comes on top.
- Curves of clips have a kind as well. One of kind = takes the place of the track's curve while its clip plays, the others are laid over it.
- **Automation clips** are blocks in a lane, with a curve of their own, a name and a colour. Where none is, the lane's own
  curve is heard. They loop, link, stretch, turn around, and can be kept in a library in `Music/TrackCraft/Skia/Automation`.

### Lanes

- Buttons of a lane: record into this curve (dot), points or clips (two blocks), kind of curve (`=`, `±`, `×`),
  on or off, open what the lane belongs to, remove.
- An offset lane is drawn in blue around a dashed middle, a scale lane is filled in amber from its top, the value itself has the colour of its track.
- **Frame around selected points**, with the pointer (tool 4): the top or bottom handle scales from the other side,
  or with `Ctrl` around the middle. A corner leans that end. A side spreads the points in time. The keys are `Ctrl+Up`/`Down`, `B`,
  `Ctrl+Shift+Up`/`Down`, `Alt+Shift+Up`/`Down`, `Alt+Left`/`Right`.
- With the time tool (5) there is no frame: a press belongs to marked time and its handles.

### Automation clips with the tools

- **Pointer** (4): a drag moves, `Ctrl` copies, `Ctrl+Alt` links a copy, `Alt` slides the content. The right edge trims, with `Ctrl` repeats, with `Alt` changes the pace. The left edge trims.
- **Time** (5): marks time, over several lanes. **Pencil** (6): makes a clip of the time that it is dragged over, which sounds the same; a click makes one of a bar.
- **Knife** (7): a click splits, `Alt`+drag splits at every grid line. **Eraser** (8): deletes what it touches, with `Alt` only that part.
- Marked time that is deleted, moved up, repeated, or turned around takes its automation clips along. One that is turned around has content of its own from then on.

### Automation page and inspector

- **Kind** and **Flatten** on the automation page (`F11`). **Curves of the clip** in the inspector names each curve and its kind. A clip with such curves has the sign `×` or `±` in its title.


### Automation: controls

- **Kind of curve** — no key (command list). Whether this curve is the value itself, moves it up and down, or scales it.
- **Flatten the curves of this setting** — no key (command list). Put the curves over this setting into its own.

### Automation lanes: clips

- **Automation clips or points** — `P`. Let the pointer and the keys take hold of automation clips in this lane, or of points.
- **Make an automation clip** — `G`. Turn marked time, selected points or the bar at the playhead into a clip. It sounds the same.
- **Dissolve automation clips** — `Shift+G`. Turn the selected automation clips, or all of this lane, into points. It sounds the same.

### Automation clips: select and move

- **Previous automation clip** — `Left`. Select the automation clip before.
- **Next automation clip** — `Right`. Select the next automation clip.
- **Add the automation clip before** — `Shift+Left`. Take the one before into the selection.
- **Add the next automation clip** — `Shift+Right`. Take the next one into the selection.
- **Select all automation clips of a lane** — `Ctrl+A`. Select every automation clip in this lane.
- **Move automation clips earlier** — `Ctrl+Left`. Move them to the grid line before.
- **Move automation clips later** — `Ctrl+Right`. Move them to the next grid line.
- **Move automation clips 1 ms earlier** — `Ctrl+Shift+Left`. Move them by a millisecond.
- **Move automation clips 1 ms later** — `Ctrl+Shift+Right`. Move them by a millisecond.
- **Move automation clips to the lane above** — `Ctrl+Up`. Put them into the lane above, at the same time.
- **Move automation clips to the lane below** — `Ctrl+Down`. Put them into the lane below, at the same time.
- **Next kind of automation clip** — `K`. Move them to the lane of the value itself, the offset or the scale.
- **Previous kind of automation clip** — `Shift+K`. The kind before.
- **Leave the automation clips** — `Esc`. Clear the selection, or give the keys back to the arrangement.
- **List automation clip keys** — `H`. List the keys of automation clips, and change them.

### Automation clips: change

- **New automation clip** — `N`, `Insert`. Make one of the marked time or of the bar at the playhead.
- **Change the points of an automation clip** — `Enter`, `Keypad Enter`. Turn the lane to points and mark the time of this automation clip.
- **Trim the end earlier** — `Alt+Left`. Move the right edge to the grid line before.
- **Trim the end later** — `Alt+Right`. Move the right edge to the next grid line.
- **Trim the start earlier** — `Alt+Shift+Left`. Move the left edge to the grid line before.
- **Trim the start later** — `Alt+Shift+Right`. Move the left edge to the next grid line.
- **Slide the content earlier** — `,`. Move what is between the edges by a sixteenth.
- **Slide the content later** — `.`. Move what is between the edges by a sixteenth.
- **Loop an automation clip** — `R`. Repeat what is between the edges once the clip is longer, or stop that.
- **One round more** — `]`. Repeat the content once more.
- **One round less** — `[`. Take the last round away.
- **Stretch an automation clip** — `Shift+]`. Make the content slower, so that it ends on the next grid line.
- **Squeeze an automation clip** — `Shift+[`. Make the content faster, so that it ends on the grid line before.
- **Reverse an automation clip** — `X`. Turn the content around in time, or marked time while no clip is selected.
- **Split an automation clip** — `S`. Cut the selected ones at the playhead, or all at both ends of marked time.
- **Join automation clips** — `J`. Make one of the selected ones, with what is heard between them.
- **Mute an automation clip** — `M`. Leave the selected ones out, or hear them again.
- **Delete automation clips** — `Delete`, `Backspace`. Delete the selected ones, or what is in marked time. The curve below is heard.

### Automation clips: copies and names

- **Copy automation clips** — `Ctrl+C`. Copy the selected ones.
- **Cut automation clips** — `Ctrl+X`. Copy the selected ones and delete them.
- **Paste automation clips** — `Ctrl+V`. Put copied ones at the playhead, also into another lane.
- **Paste linked automation clips** — `Shift+V`. Put copied ones at the playhead, linked with the original.
- **Duplicate automation clips** — `Ctrl+D`. Put a copy behind the selected ones.
- **Duplicate as linked automation clips** — `L`. Put a linked copy behind. What is changed in one changes in all.
- **Make an automation clip unique** — `U`. Give linked ones content of their own.
- **Name automation clips** — `E`. Type a name for the selected ones.
- **Next colour of automation clips** — `C`. Colour the selected ones.
- **Previous colour of automation clips** — `Shift+C`. The colour before.
- **Save an automation clip** — `A`. Save the selected one in the library, by name.
- **Automation clip from the library** — `B`. Find one in the library and put it at the playhead.

### Automation lanes

- **Lane of the setting's own curve** — no key (command list). Open the lane with the value itself, for this lane or the control that was moved last.
- **Lane that moves the value up and down** — no key (command list). Open a relative lane for this setting. Its middle changes nothing.
- **Lane that scales the value** — no key (command list). Open a relative lane for this setting that takes its value towards zero. Its top changes nothing.

### Automation lanes: the lane

- **Next kind of curve** — `O`. Open the lane of the value itself, of what moves it up and down, or of what scales it.
- **Previous kind of curve** — `Shift+O`. The kind before.
- **Write into this curve** — `W`. Moves of this setting's control are written into this curve while writing, or into its own again.
- **Flatten the curves of this setting** — `F`. Put the curves over this setting, and those of its clips, into its own. It sounds the same.
- **Make this curve relative** — `Shift+F` *(on its branch: `R`)*. Split it into a flat curve and an offset with the way it goes. It sounds the same.

## 4. Every key in these places


### Events of an audio clip

| Key | Command |
|---|---|
| `Tab` | Next event or point |
| `Shift+Tab` | Previous event or point |
| `Shift+Right` | Choose next event too |
| `Shift+Left` | Choose previous event too |
| `Ctrl+A` | Choose all events |
| `Esc` | Cancel or choose no event |
| `Left` | Event cursor left |
| `Right` | Event cursor right |
| `Ctrl+Home` | Event cursor to start of clip |
| `Ctrl+End` | Event cursor to end of clip |
| `N` | Next onset in events |
| `Shift+N` | Previous onset in events |
| `Ctrl+Right` | Move events later |
| `Ctrl+Left` | Move events earlier |
| `Ctrl+Shift+Right` | Move events slightly later |
| `Ctrl+Shift+Left` | Move events slightly earlier |
| `Alt+Right` | Event end later |
| `Alt+Left` | Event end earlier |
| `Alt+Shift+Right` | Event start later |
| `Alt+Shift+Left` | Event start earlier |
| `Ctrl+Alt+Right` | Slide audio in events later |
| `Ctrl+Alt+Left` | Slide audio in events earlier |
| `Q` | Quantize events |
| `;` | Less quantize strength for events |
| `'` | More quantize strength for events |
| `W` | Swap two events |
| `R` | Shuffle events |
| `B` | Event earlier in order |
| `Shift+B` | Event later in order |
| `S` | Split event at cursor |
| `C` | Slice events at onsets |
| `Alt+C` | Slice events on the grid |
| `Shift+C`, `Alt+Shift+C` | Slice events at warp markers |
| `G` | Join events |
| `Shift+G` | Print events as one |
| `D` | Duplicate events |
| `Delete`, `Backspace` | Delete events or point |
| `Shift+Delete`, `Shift+Backspace` | Delete events and close gap |
| `Ctrl+C` | Copy events |
| `Ctrl+X` | Cut events |
| `Ctrl+V` | Paste events |
| `X` | Bounce events to one file |
| `K` | Drum kit from events |
| `Y` | Sampler from events |
| `T` | Stretch event end later |
| `Shift+T` | Stretch event end earlier |
| `Alt+T` | Stretch event start later |
| `Alt+Shift+T` | Stretch event start earlier |
| `L` | Make events one length |
| `M` | Next stretch mode of events |
| `Shift+M` | Previous stretch mode of events |
| `Shift+F` | Formants or gap filling of events |
| `Ctrl+Up` | Raise event pitch |
| `Ctrl+Down` | Lower event pitch |
| `Ctrl+Shift+Up` | Raise event pitch slightly |
| `Ctrl+Shift+Down` | Lower event pitch slightly |
| `Ctrl+Page Up` | Raise event formants |
| `Ctrl+Page Down` | Lower event formants |
| `V` | Reverse events |
| `O` | More onsets in events |
| `Shift+O` | Fewer onsets in events |
| `0`, `Keypad 0` | Undo stretch or curve of events |
| `Alt+Up` | Raise event gain |
| `Alt+Down` | Lower event gain |
| `Alt+Shift+Up` | Raise event gain slightly |
| `Alt+Shift+Down` | Lower event gain slightly |
| `.` | Pan events right |
| `,` | Pan events left |
| `U` | Mute events |
| `Z` | Normalize peak of events |
| `Shift+Z` | Normalize loudness of events |
| `A` | Crossfade events |
| `Shift+A` | Shape of crossfades |
| `Alt+A` | Crossfade on split |
| `Alt+]` | Longer crossfades |
| `Alt+[` | Shorter crossfades |
| `Ctrl+]` | Longer event fade in |
| `Ctrl+[` | Shorter event fade in |
| `Ctrl+Shift+]` | Longer event fade out |
| `Ctrl+Shift+[` | Shorter event fade out |
| `Alt+F` | Shape of event fade in |
| `Alt+Shift+F` | Shape of event fade out |
| `E` | Next curve of events |
| `Shift+E` | Previous curve of events |
| `Enter`, `Keypad Enter` | Add point or onset at cursor |
| `Shift+Enter`, `Shift+Keypad Enter` | Shape behind point |
| `Up` | Raise point of event |
| `Down` | Lower point of event |
| `Shift+Up` | Raise point of event slightly |
| `Shift+Down` | Lower point of event slightly |
| `/`, `Keypad /` | Next page beside the events |
| `Alt+L` | Events play more often |
| `Alt+Shift+L` | Events play less often |
| `Ctrl+Alt+E` | Next condition of events |
| `Ctrl+Alt+Shift+E` | Previous condition of events |
| `Ctrl+Alt+B` | Longer pattern of passes |
| `Ctrl+Alt+Shift+B` | Shorter pattern of passes |
| `Alt+Z` | Next pass of the pattern |
| `Alt+Shift+Z` | Switch the marked pass |
| `Alt+R` | More repeats of events |
| `Alt+Shift+R` | Fewer repeats of events |
| `Alt+G` | Longer steps between repeats |
| `Alt+Shift+G` | Shorter steps between repeats |
| `Alt+S` | Repeats speed up |
| `Alt+Shift+S` | Repeats slow down |
| `Ctrl+Alt+S` | Repeats grow louder |
| `Ctrl+Alt+Shift+S` | Repeats fade |
| `Ctrl+Shift+O` | Remove operators of events |
| `Ctrl+Shift+N` | New seed for clip |
| `Ctrl+Alt+O` | Write out operators |
| `Ctrl+Alt+Shift+O` | Write out operators in the marked time |
| `Ctrl+Shift+I` | Operators for slices |
| `Ctrl+Shift+Y` | Fills of the project |
| `Alt+N` | Name events |
| `Shift+U` | Colour of events |
| `P` | Loop clip of events |
| `J` | Playhead to event cursor |
| `[` | Coarser grid for events |
| `]` | Finer grid for events |
| `Page Up` | Scroll events left |
| `Page Down` | Scroll events right |
| `+`, `=`, `Keypad +` | Zoom in on events |
| `-`, `Keypad -` | Zoom out of events |
| `F` | Show all events |
| `I` | Back to clip page |
| `H` | Event keys |
| `Shift+4` | Choose events of same name |
| `Ctrl+Shift+4` | Choose events of same color |
| `Alt+K` | Curves of events for settings |

### Event curves

| Key | Command |
|---|---|
| `A`, `Enter`, `Keypad Enter` | Add event curve |
| `M` | Event curve for the control you move |
| `Page Down` | Next event curve |
| `Page Up` | Previous event curve |
| `Shift+Delete`, `Shift+Backspace` | Remove event curve |
| `Ctrl+Shift+Delete` | Remove all event curves |
| `E` | Same event curve on all selected |
| `Ctrl+C` | Copy event curves |
| `Ctrl+V` | Paste event curves |
| `Esc` | Leave event curves |
| `H` | Event curve keys |
| `Right` | Next point of event curve |
| `Left` | Previous point of event curve |
| `Shift+Right` | Choose next curve point too |
| `Shift+Left` | Choose previous curve point too |
| `Ctrl+A` | Choose all points of event curve |
| `N` | Add point to event curve |
| `Delete`, `Backspace` | Remove points of event curve |
| `Up` | Raise points of event curve |
| `Down` | Lower points of event curve |
| `Shift+Up` | Raise curve points slightly |
| `Shift+Down` | Lower curve points slightly |
| `Ctrl+Right` | Move curve points later |
| `Ctrl+Left` | Move curve points earlier |
| `Ctrl+Shift+Right` | Move curve points slightly later |
| `Ctrl+Shift+Left` | Move curve points slightly earlier |
| `S` | Shape of event curve |
| `Shift+S` | Previous shape of event curve |
| `Alt+Up` | Bend event curve |
| `Alt+Down` | Bend event curve the other way |
| `F` | Ready-made event curve |
| `Shift+F` | Previous ready-made event curve |
| `Ctrl+Up` | More of event curve |
| `Ctrl+Down` | Less of event curve |
| `Ctrl+Shift+Up` | Slightly more of event curve |
| `Ctrl+Shift+Down` | Slightly less of event curve |
| `Alt+Right` | Longer event curve |
| `Alt+Left` | Shorter event curve |
| `Alt+Shift+Right` | Slightly longer event curve |
| `Alt+Shift+Left` | Slightly shorter event curve |
| `C` | Event curve in beats or seconds |
| `O` | Loop event curve |
| `T` | Event curves over repeats |

### Automation lanes

| Key | Command |
|---|---|
| `Left` | Previous point |
| `Right` | Next point |
| `Shift+Left` | Add the point before |
| `Shift+Right` | Add the next point |
| `Ctrl+A` | Select all points of a lane |
| `M` | Mark time in a lane |
| `Page Up`, `Shift+Tab` | Lane above |
| `Page Down`, `Tab` | Lane below |
| `Shift+Page Up` | Mark the lane above as well |
| `Shift+Page Down` | Mark the lane below as well |
| `Esc` | Leave the lane |
| `H` | List automation lane keys |
| `N`, `Insert` | Add a point in the lane |
| `Delete`, `Backspace` | Delete points |
| `Alt+Enter`, `Alt+Keypad Enter` | Type value and time |
| `Up` | Raise values |
| `Down` | Lower values |
| `Shift+Up` | Raise values slightly |
| `Shift+Down` | Lower values slightly |
| `Ctrl+Left` | Move automation earlier |
| `Ctrl+Right` | Move automation later |
| `Ctrl+Shift+Left` | Move automation 1 ms earlier |
| `Ctrl+Shift+Right` | Move automation 1 ms later |
| `Alt+Up` | Bend the line up |
| `Alt+Down` | Bend the line down |
| `S` | Next line shape |
| `Shift+S` | Previous line shape |
| `Ctrl+C` | Copy automation |
| `Ctrl+X` | Cut automation |
| `Ctrl+V` | Paste automation |
| `Ctrl+Up` | Scale values up |
| `Ctrl+Down` | Scale values down |
| `B` | Scale around |
| `Ctrl+Shift+Up` | Tilt the end up |
| `Ctrl+Shift+Down` | Tilt the end down |
| `Alt+Shift+Up` | Tilt the start up |
| `Alt+Shift+Down` | Tilt the start down |
| `Alt+Right` | Stretch automation |
| `Alt+Left` | Squeeze automation |
| `Ctrl+D` | Duplicate automation |
| `Ctrl+Shift+D` | Repeat automation |
| `X` | Reverse automation in time |
| `I` | Mirror automation values |
| `K` | Thin automation |
| `T` | Next automation tool |
| `Shift+T` | Previous automation tool |
| command list | Point tool |
| command list | Range tool |
| command list | Pencil tool |
| command list | Line tool |
| command list | Shape tool |
| command list | Knife in lanes |
| command list | Eraser tool |
| `Enter`, `Keypad Enter` | Use the automation tool |
| `Q` | Next shape to repeat |
| `Shift+Q` | Previous shape to repeat |
| `]` | Longer shapes |
| `[` | Shorter shapes |
| `Shift+]` | Deeper shapes |
| `Shift+[` | Shallower shapes |
| `J` | Other random steps |
| `Shift+J` | Random steps before |
| `.` | Fewer points |
| `,` | More points |
| `C` | Curve on or off |
| `U` | Hand this setting back to its curve |
| `D` | Open what the lane belongs to |
| `O` | Next kind of curve |
| `Shift+O` | Previous kind of curve |
| `W` | Write into this curve |
| `F` | Flatten the curves of this setting |
| `Shift+F` | Make this curve relative |
| `Z` | Next lane height |
| `Shift+Z` | Previous lane height |
| `V` | Fold the lane |
| `Ctrl+Page Up` | Move the lane up |
| `Ctrl+Page Down` | Move the lane down |
| `Shift+Delete`, `Shift+Backspace` | Remove the lane |
| `P` | Automation clips or points |
| `G` | Make an automation clip |
| `Shift+G` | Dissolve automation clips |

### Automation clips

| Key | Command |
|---|---|
| `Left` | Previous automation clip |
| `Right` | Next automation clip |
| `Shift+Left` | Add the automation clip before |
| `Shift+Right` | Add the next automation clip |
| `Ctrl+A` | Select all automation clips of a lane |
| `Ctrl+Left` | Move automation clips earlier |
| `Ctrl+Right` | Move automation clips later |
| `Ctrl+Shift+Left` | Move automation clips 1 ms earlier |
| `Ctrl+Shift+Right` | Move automation clips 1 ms later |
| `Ctrl+Up` | Move automation clips to the lane above |
| `Ctrl+Down` | Move automation clips to the lane below |
| `K` | Next kind of automation clip |
| `Shift+K` | Previous kind of automation clip |
| `Esc` | Leave the automation clips |
| `H` | List automation clip keys |
| `N`, `Insert` | New automation clip |
| `Enter`, `Keypad Enter` | Change the points of an automation clip |
| `Alt+Left` | Trim the end earlier |
| `Alt+Right` | Trim the end later |
| `Alt+Shift+Left` | Trim the start earlier |
| `Alt+Shift+Right` | Trim the start later |
| `,` | Slide the content earlier |
| `.` | Slide the content later |
| `R` | Loop an automation clip |
| `]` | One round more |
| `[` | One round less |
| `Shift+]` | Stretch an automation clip |
| `Shift+[` | Squeeze an automation clip |
| `X` | Reverse an automation clip |
| `S` | Split an automation clip |
| `J` | Join automation clips |
| `M` | Mute an automation clip |
| `Delete`, `Backspace` | Delete automation clips |
| `Ctrl+C` | Copy automation clips |
| `Ctrl+X` | Cut automation clips |
| `Ctrl+V` | Paste automation clips |
| `Shift+V` | Paste linked automation clips |
| `Ctrl+D` | Duplicate automation clips |
| `L` | Duplicate as linked automation clips |
| `U` | Make an automation clip unique |
| `E` | Name automation clips |
| `C` | Next colour of automation clips |
| `Shift+C` | Previous colour of automation clips |
| `A` | Save an automation clip |
| `B` | Automation clip from the library |

### Stretch page

| Key | Command |
|---|---|
| `Down` | Next row |
| `Up` | Previous row |
| `Right` | Raise marked setting |
| `Left` | Lower marked setting |
| `Enter`, `Keypad Enter` | Use marked row |
| `Esc` | Close stretch page |

## 5. Touch and pen (branch fleet/tc-r24-touch, and what the merge added)

No key of the parts above moved when touch and pen came in. One key is new: `Menu`.

### What it is

Fingers and pens work the whole program. A finger does what the mouse does with the tool in hand;
two fingers move and zoom what is on show; a finger that rests opens a ring of actions. In touch
mode rows, buttons, handles and scroll bars are at least nine millimetres large, or a tap enlarges
the place where they are not. With touch mode off, sizes, drawing and the mouse are as before.

### Commands

| Command | Key | What it does |
|---|---|---|
| Ring of actions | `Menu` | Actions for what is under the pointer, or for what is selected or has the keys. The same key closes it |
| Next touch mode | none | Larger rows and buttons: never, always, or after a finger was used |
| Modifier keys on screen | none | Shows or hides the strip with Shift, Ctrl, Alt and No snap in touch mode |
| Go to Keys page | none | Keys and pads for ten fingers, with a bend and a timbre for every note |
| Go to touch and pen settings | none | Sizes for fingers, knobs, the ring, the page with keys, and what a pen does |
| Next layout of the Keys page | none | Piano keys, pads in the key of the project, pads in fourths, or drum pads |
| Slides on the Keys page | none | A finger bends its note and changes its timbre, or plays every key it comes to |
| Next velocity of touched keys | none | By the place on a key, by pressure where the screen has it, or that of the letters |

`Menu` is free in every place of the parts above, also while the letters are a piano.

### Gestures

| Gesture | What it does |
|---|---|
| Tap | A click where it was meant. A small control takes a finger from around it, up to its neighbour |
| Two taps | A double click |
| Drag on a page | What the tool in hand does there: select, move, trim, draw, cut, erase |
| Rest on a clip, note, event, point, track, strip, slot, device or empty space | Opens the ring of actions for it |
| Rest where a drawing tool is in hand and nothing is there | Frames things from there, without drawing |
| Rest on a button | Shows what the button does, and does not press it |
| Drag with two fingers | Moves the view |
| Pinch | Zooms time and height, each by its own direction. What is between the fingers stays there |
| Flick | The view runs on until it rests, reaches its end or is caught by a finger |
| Drag with one finger in a list | Scrolls the list. After a rest on a file of the library, the finger carries it to the tracks |
| Several fingers on faders, knobs, sends and slots | Each finger holds its own control |
| Drag a knob | Up and down, or around it, as the setting **Knobs** says |
| Tap between two small controls | A glass enlarges that place. The next tap in it picks one. It closes by a tap beside it or by itself after five seconds |

What a second finger or a pen interrupts is taken back, and leaves no step in the history.

### Automation clips, lanes and frames with fingers

| Gesture | What it does |
|---|---|
| Drag an automation clip | Moves it. With Ctrl on the strip it copies, with Ctrl and Alt it makes a linked copy, with Alt it slides what is in it |
| Drag an edge of a clip | Trims it. At the right edge Ctrl loops and Alt stretches |
| Drag over empty time in a lane of clips | Makes a clip there |
| Rest on a clip | Opens its ring. Mute is in it, as a finger has no right click |
| Tap, drag and draw in a lane, also in a relative one | The same as with the mouse. A point takes a finger over nine millimetres |
| Handles of the frame around chosen points | Every handle is as large as a finger needs and has a place of its own. In low lanes they stand beside the points |
| Two fingers over clips and lanes | Move and zoom the arrangement, and change no clip |

### Curves of events, operators and the stretch page with fingers

| Gesture | What it does |
|---|---|
| Tap in the curve | Adds a point, where the curve has none |
| Drag a point | Moves it. Ctrl draws, Shift marks, Alt bends |
| Rest on a point | Opens the ring "Event curve", which also removes it |
| **Settings** left of the piano roll | Opens the curves for settings of the track |
| Drag a value on the pages Event, Operators and Curves | Turns it, as with the wheel. A tap uses a button |
| Tap a row of the stretch page | Uses that mode. The arrows beside a setting change it |

A clip that shows "Stretching N%" can be dragged as well. Finished audio waits until nothing is held.
If the clip itself was changed meanwhile, its new audio is not used, and the status line says so.

### Strip with modifier keys

At the lower end of the window in touch mode: Undo, Redo, Shift, Ctrl, Alt, No snap, Esc, Keys page,
Commands, Touch settings. A tap on Shift, Ctrl, Alt or No snap holds it for the next gesture, a
second tap until it is tapped again. A finger that stays on it holds it for the other fingers.
**No snap** lets everything go where the finger is, and not to the grid.

### Ring of actions

Eight actions around the finger and eight more behind **More** in the middle. Slide to one and lift, or
lift in the middle and tap one. With keys: arrows choose, `Tab` shows the other half, `Enter` does it, `Esc` closes.
An action that cannot be done now is dim, and says why. Lists begin at the top and go clockwise.
Every place can have another command in the settings.

| Ring for | First half | Second half |
|---|---|---|
| Clip | Split clip, Duplicate clip, Copy, Mute clips, Delete clip, Rename clips, Cut, Open clip | Paste, Next arrangement clip color, Bounce in place, Deactivate clips, Zoom to selection, Select all clips, Show or hide takes, Select nothing |
| Note | Note cursor up an octave, Duplicate notes, Copy notes, Quantize starts, Note cursor down an octave, Delete notes, Cut notes, Mute notes | Raise velocity, Lengthen notes, Select all notes, Velocity ramp, Lower velocity, Shorten notes, Add next note to selection, Note tools |
| Event | Split event at cursor, Duplicate events, Copy events, Reverse events, Delete events or point, Normalize peak of events, Cut events, Mute events | Paste events, Raise event pitch, Raise event gain, Join events, Sampler from events, Lower event pitch, Lower event gain, Stretch modes and settings |
| Event with operators | Write out operators, Events play more often, More repeats of events, New seed for clip, Remove operators of events, Next condition of events, Fewer repeats of events, Events play less often | Split event at cursor, Duplicate events, Copy events, Next page beside the events, Delete events or point, Stretch modes and settings, Cut events, Mute events |
| Event curve | Shape of event curve, Ready-made event curve, Copy event curves, Same event curve on all selected, Remove points of event curve, Loop event curve, Paste event curves, Choose all points of event curve | Raise points of event curve, More of event curve, Move curve points later, Longer event curve, Lower points of event curve, Less of event curve, Move curve points earlier, Add event curve |
| Audio clip | Normalize clip peak, Reverse clip, Crop clip to region, Slice clip at onsets, Fit clip to tempo, Slice to sampler at onsets, Loop region, Edit events in clip | Raise clip pitch, Raise clip gain, Follow project tempo, Drum kit from onsets, Lower clip pitch, Lower clip gain, Stretch modes and settings, Quantize onsets |
| Automation clip | Split an automation clip, Duplicate automation clips, Copy automation clips, Mute an automation clip, Delete automation clips, Name automation clips, Cut automation clips, Change the points of an automation clip | Paste automation clips, Duplicate as linked automation clips, Reverse an automation clip, Loop an automation clip, Make an automation clip unique, Next colour of automation clips, Join automation clips, Select all automation clips of a lane |
| Automation | Next line shape, Duplicate automation, Copy automation, Type value and time, Delete points, Reverse automation in time, Cut automation, Mirror automation values | Raise values, Paste automation, Stretch automation, Thin automation, Lower values, Make this curve relative, Squeeze automation, Make an automation clip |
| Track | Rename track, Duplicate track, Copy track, Next track color, Delete track, Group tracks in folder, Paste track, Bounce track to audio | Automation lanes, Move track up, Taller track, Solo safe track, Fold or unfold, Move track down, Shorter track, Show or hide takes |
| Mixer strip | Reset strip control, Add strip send, Copy devices, Solo safe strip, Deactivate strip, Rename track, Paste devices, Cue strip | Solo strip alone, Duplicate track, Next track color, Next crossfader side, Delete track, Fold strip, Send before or after fader, Group tracks in folder |
| Slot or scene | Launch, record or pin, Duplicate slot or scene, Copy slot or scene, Record into slots, Clear slot or remove scene, Name clip or scene, Paste slot or scene, Edit notes of slot | Launch scene, Next clip color, Slot to arrangement, Insert scene here, Stop launched clip, Cut slot or scene, Deactivate slot, Arrangement clip to slot |
| Device | Go to Device page, Device: Power, Chain: Move, Chain: Add or remove, Chain: Add or remove (the other way), Device: Preset, Chain: Move (the other way), Device: Type | Copy devices, Device: Family, Show this setting's lane, Go to Modulator page, Paste devices, Device: Preset (the other way), Device: Type (the other way), Go to Sound page |
| Patch | Add module, Duplicate nodes, Copy nodes, Bypass nodes, Remove nodes or cable, Name node, Paste nodes, Swap module | Show whole patch, Frame nodes, Choose all nodes, Unplug, Cut nodes, Write text on canvas, Save patch, Load patch |
| Empty space | Paste, Add marker, Snap to grid, Select all in range, Insert silence, Loop marked time, Select all clips, Open or import | Fit arrangement, Redo, Zoom in, Rename track, Back to last view, Undo, Zoom out, Command palette |
| Between notes | Paste notes, Select all notes, Finer note grid, Snap to grid, Add note, Playhead to note cursor, Coarser note grid, Note preview on or off | Show all notes, Redo, Zoom in on notes, Step input on or off, Note tools, Undo, Zoom out of notes, Note effects of this track |

### Keys page

Tab **Keys**, or the button **Keys page** on the strip.

| Control | What it does |
|---|---|
| Piano keys, Pads in the key, Pads in fourths, Drum pads | What lies on the page |
| From, with minus and plus | Lowest octave |
| Octaves, with minus and plus | How many octaves are shown |
| Latch | Played notes go on until they are played again |
| Slides | On: along the keys a finger bends its note, up and down it changes the timbre. Off: it plays every key it comes to |
| By place, By pressure, Even | Where the velocity comes from. By place, lower on a key is louder |

Ten fingers play ten notes, each with a bend and a timbre of its own. The letters play beside them
if "Play with computer keys" is on, and a text field that is typed into comes before the letters.

### Settings: Touch and pen

Reached from the settings page, the strip, or the command list. They belong to the program and not to a project.

| Setting | Values |
|---|---|
| Touch mode | Off, On, **Automatic** (as long as a finger was used last) |
| Enlarge | **On**, Off: whether a tap between small controls enlarges them |
| Knobs | **Up and down**, Around it |
| Dots in an inch | **Auto**, or a number for a screen that does not say its size |
| Modifier keys | **On**, Off: the strip |
| Ring for, Place, Action | Which command is at which place of which ring. Lowering Action puts the usual one back |
| Usual ring | Puts all usual actions of that ring back |
| Layout, Slides, Velocity | As on the Keys page |
| Note velocity | **Pressure**, Tilt, Off: how loud a note drawn with a pen is |
| Curve level | Pressure, Tilt, **Off**: how high a curve drawn with a pen is. Off means the place, as with the mouse |
| Pressure | Light hand, **Even**, Firm hand |
| Side button | **Ring of actions**, Moves the view |
| Tilt on keys | On, **Off**: leaning the pen on a key changes its timbre |

### Pen

| Action | What it does |
|---|---|
| Draw | The tool in hand, at once and exactly where the pen is |
| Press harder on a drawn note | A louder note, by the most it was pressed |
| Press harder on a drawn curve, with Curve level on Pressure | A higher value. In a relative lane that adds, and in curves of events, a light hand stays near the middle, which changes nothing, and a firm one goes far from it, up in the upper half and down in the lower. In a lane that scales, a light hand stays near the top, which changes nothing, and a firm one lowers |
| The other end of the pen | The eraser, whatever tool is in hand. It takes the automation clips and the points of event curves that it touches. With Alt it takes only that time out of a clip, and every point of an event curve on its way, at any height |
| Side button | Opens the ring, also above the glass, or moves the view |
| A hand beside the pen | Does nothing while the pen is near, except on the Keys page and controls far from it |

Pressure, tilt, the other end and the side button count only where the system reports them.

## 6. When the system asks the program to end

A signal to end (logging out, or shutting down) is followed at once and asks nothing. Unsaved work of
every open project is kept first, also with autosave off, and is offered at the next start as after a crash. If it cannot be
kept, the program stays open and says so, and a second signal ends it.
