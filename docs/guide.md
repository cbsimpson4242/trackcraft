# TrackCraft 0.2 browser preview guide

For the native Linux app, see the [desktop guide](../desktop/README.md).

## A loop to a finished song

Set a tempo, drop in a kick loop and select the clip. The importer looks for hints like 128bpm in the filename. It estimates tempo using onset intervals, looks for regular beat counts and estimates a musical key from pitch energy. Key guesses on speech or drums can be meaningless. Check the downbeat and source BPM before trusting a long transition. Clips over a minute start with stretch disabled to avoid a long initial calculation. The editor uses stereo-linked overlap-add time stretching. Big tempo changes can cause audible smearing. For long mixes use the native tools and Rubber Band where available.

Two clips on one track sum where they overlap. Select the later of two non-repeating overlapping clips and use Alt Shift X to fill the overlap with fades. Drag with Alt for fine placement. Click on the ruler before splitting or pasting. Repeating a clip chains its playback span. Offsets and fade lengths are in beats. Split and slice create editable placements that share the original audio. For a busy track use bounce to print its effects to a new audio track while keeping the source muted.

A new arrangement snapshots clips, processing, markers, automation and mixer settings. It shares immutable source audio. The original stays available until removed from the session. Save periodically. A variation does not share later mixer edits with the original.

## Finding the controls

Use **More** (three lines on a narrow toolbar) for input and output settings, sample folders, launch capture, MIDI learn, DJ sync, bounce, slicing, crossfades and recovery. Select **Clip** in the lower panel to change pitch, source BPM or fades. Switch to **Devices** to insert effects or open volume automation. On an instrument track, **Piano roll** opens the note grid. Click an empty step to add a note, click an existing note to remove it, or Shift-click to apply the current velocity. **Fit** shows the entire timeline. Hold Ctrl while scrolling on the timeline to zoom.

## Shortcuts

| Keys | Action |
| --- | --- |
| Space, Home | Play/pause, seek to beginning |
| Ctrl S | Save project |
| Alt Shift O | Restore the older of the two autosaves |
| Ctrl Z / Ctrl Shift Z | Undo / redo |
| Ctrl C / Ctrl V / Ctrl D | Copy, paste at playhead, duplicate after selected clip |
| Ctrl E / Delete | Split at playhead / delete selected clip |
| Alt Shift K | Slice the selection at estimated transients |
| Alt Shift X | Crossfade overlapping adjacent single clips |
| Alt Shift B | Bounce the selected track |
| Alt Shift Q / Alt Shift H | Quantize to sixteenths / humanize timing and velocity |
| A W S E D F T G Y H U J K | Play notes with an instrument selected or during MIDI capture |
| Alt Shift R | Start or finish an editable launch performance |
| Alt Shift L | Follow a local clock file or disconnect |

Use the standalone launcher if the browser intercepts shortcuts. Browser-reserved shortcuts can take precedence. Save first and use the on-screen controls when available. Drag knobs vertically or use the wheel or arrow keys. Hold Shift for precision. Double-click to reset. M and S on channels are mute and solo.

## Performing

A clip launch during playback takes effect at the next beat. Scenes trigger the corresponding clip index across tracks. Back to Arrangement restores timeline playback. For an editable performance, start capture while stopped, launch scenes or individual loops and press Stop to save a new arrangement. Capture is intended for a fixed tempo with no edits or seeking. It records clip positions and cuts, not a recording of every live parameter movement. Shared effects and existing automation remain track settings. Check joins and fades afterwards. Capture is bounded to 12,000 events and 1,024 clips per track.

## Audio and MIDI

The room send feeds a shared reverb. Volume automation multiplies the mixer fader. Audition defaults to the main output. Use Alt Shift P for the optional second device. A browser recording uses a single selected input stream. It adds a new take when recording ends. If the browser cannot decode it, the app tries to download the original recording. Use headphones and check alignment manually. The first version has no latency calibration, punch-in or multichannel take comping.

MIDI files use formats 0 and 1 with ticks per quarter note. Imports use project tempo, do not recreate program changes and ignore pedal data. Use short patterns of up to 256 beats and 4,096 notes per part. The internal instruments render notes to audio on edit. Changes to a pattern can replace edited clip material, so use a duplicate or bounce before destructive rearrangement.

## Browser limits

Up to 48 tracks, 512 source buffers, 256 MiB of decoded source audio per saved session, ten minutes per source or browser export, twelve arrangements, twelve effects per track. Device and arrangement changes can briefly interrupt playback. Pitch processing and waveform calculation can take time after a large import. Save a separate copy before recording or trying a performance. The audio thread and hardware routing still need live stress testing.

## Assign a MIDI controller

In Chromium, move a mixer fader, pan, send, mute, solo, polarity switch, master gain or a device control. You can also launch a clip to select its launch action. Press Alt Shift M and allow MIDI access, then move the matching hardware control. Use absolute 7-bit CC messages for knobs and faders. Switches and launching accept a note-on or a rising CC. A fader waits until the hardware crosses the software position to avoid large gain jumps. Repeat the shortcut to cancel learning. Alt Shift U clears all assignments. Assignments stay in memory for the current session and clear on New or Open. MIDI recording hears notes separately, including mapped buttons. Test your controller before recording.

## Send auditions to headphones

Choose a main output in Audio Settings and allow the browser to list audio devices. Alt Shift P cycles through browser-visible outputs on other device groups. Read the device name in the status area. Alt Shift I explicitly routes audition back to main. Disconnecting a cue device pauses audition until you select a route. Changing the main output requires clearing the cue route first.

The setting affects track previews and sample auditions. Keyboard notes, MIDI monitoring and timeline playback stay on main. Routing resets when you close the app. Some interfaces expose only one stereo output to a browser. This does not split a four-channel interface into separate cue and main pairs. Verify the physical routing at low volume before a session. The automated tests use simulated output devices.
