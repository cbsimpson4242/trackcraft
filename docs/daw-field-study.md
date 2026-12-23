# TrackCraft field study: play a variation, keep the performance

18 December 2026 · Native Linux editor · Research and proposed acceptance tests, **not** a release announcement

**Design for the moment a musician likes a mistake.** Let them hold a drum fill while the bass keeps going, let go to rejoin the song on the right beat, then edit just that fill. They should not have to reproduce the performance, flatten the mix, or wonder whether editing a chorus also changed the intro.

Start with the [seven-minute point in the Bitwig demonstration](https://www.youtube.com/watch?v=Vx20E5qvW6A&t=423s), then try the [reference test](#a-reference-test-that-runs-today). The [video notebook](#video-notebook) links to each example. See the [workstation design](native-daw.md) for the broader release requirements.

## What changed the design

**The performance is editable material.** In the Bitwig walkthrough, a musician duplicates a full scene, removes parts to create an intro, drags sections into a timeline, makes small cuts, consolidates and returns the result to a slot. Later, three breakbeat ideas become a new phrase. In the close sequence at 7:01–7:41, the grid stays visible while short regions accumulate on the right, become longer consolidated regions, then appear in another column.[19] The other direction matters just as much: Astevall prepares finished songs as reusable stems, loops and one-shots, keeping kick and bass in familiar positions.[34] EtherLoops starts with a silent arrangement before choosing instruments.[48] **Decision:** support both directions without requiring a populated grid, and allow silent placeholders. Capture the *decisions* as well as offering a stereo print.

**Stopping a clip is different from returning to the timeline.** Bitwig gives either the Launcher or the Arranger control of a track. Even stopping a launcher slot can keep the timeline from sounding.[18] Live also requires an explicit return when playback differs from the arrangement.[12][25]

In Thavius Beck's example an alternate launch has no quantization, enters in phase and returns on release; the primary launch waits for the bar and starts at the beginning.[20] The manual distinguishes launch settings, release actions and scene overrides.[2] **Decision:** do not overload selection, mute, stop, return and what is playing into one flag.

**Recordings need a reversible choice of takes.** Bitwig paints a composite above its sources, REAPER keeps phrases selectable even after collapsing lanes, and Logic separates choosing phrases from flattening them.[3][26][63]

REAPER's drum recording example shows aligned edits across multiple microphones.[39] Live also demonstrates comping MIDI takes.[64] **Decision:** represent a comp as a set of time spans that choose a take, not a pile of clips playing together. Keep all sources and an explicit, independent bounce operation. For MIDI, handle held notes and sustain at seams rather than applying audio crossfades.

**The plumbing is an instrument.** Stimming takes the kick before its fader, feeds a reverb and shapes the return using a separate control path. The kick can disappear while the rumble remains.[24] A superficially similar curve can instead be clock-driven.[52] **Decision:** distinguish audio sends, detector inputs and parameter modulation. Label pre/post position and mute behavior. A hidden global rule that skips all muted inputs would break this patch. The existing mixer may skip inaudible strips; introduce dependency-aware scheduling before promising pre-mute sends.

## How Bitwig grew, and what can actually be known

Bitwig describes a four-person founding in Berlin in 2009 and a 2014 product launch.[9] In a **2013 pre-release interview**, Dom describes developing for multiple platforms, moving between studio and stage, and using an internal modular environment to build devices (0:28, 2:29, 4:15). He also describes limiting the initial plug-in scope (5:45).[58] Do not turn planned version numbers in that interview into shipping facts. The public chronology places modulators in Studio 2 (2017), The Grid in 3 (2019), comping in 4 (2021), and wider modulation and performance tools in 5 (2023).[8] The Studio 6 walkthrough demonstrates aliases, keys, editing and automation clips.[6][59] The lesson for us is sequencing: make our own devices use the same parameters and event system we want to expose later. Don't start with a patch-cable canvas.

The public architecture overview describes asynchronous device availability, in-context preset audition and engine recovery.[1] The hosting guide is more specific than the marketing summary: it allows hosting in the engine, together elsewhere, by manufacturer, by plug-in or individually. The first can take down the engine; the others have different failure scopes.[4][5] These are **behavioral descriptions**, not access to Bitwig's private source. They do not prove a language split, scheduling algorithm, memory layout, zero dropouts or a security sandbox. The engineering references below are separate, inspectable projects.

- **Time:** Paul Davis explains a first-note edge case when converting between musical and audio positions (3:03:32–3:04:27).[67] Ardour 7.0 actually defines distinct time domains and computes candidate transitions using the tempo map in `Trigger::compute_quantized_transition`.[72][73] For TrackCraft keep integer sample positions for recorded audio, rational musical positions for notes and launches, and a monotonic render sequence distinct from looping song position. Convert absolute boundaries once per tempo-map revision. Define intervals as half-open; do not add rounded beat lengths repeatedly.
- **Events:** CLAP's `events.h` distinguishes parameter values, modulation and note expression with offsets within a buffer.[15] Its `process.h` requires sample-sorted input events; `thread-check.h` specifies execution contexts.[17][16]
- **Parameter state:** Bique's talk and u-he's demonstration show that modulation can change what one note sounds like while the performer still adjusts the underlying knob.[35][66] Bitwig also exposes a way to restore automation after a manual override.[7] Keep automation, override and modulation separately addressable. Do not save transient modulation as the new base value.
- **Exchange:** DAWproject's example maps musical beats to source seconds with warp points; its schema separates placement time, play start, loop extent and fades.[13][14] Treat interchange as an adapter. Preserve unsupported data in the original, report losses by track and offer rendered alternatives. Do not make a third-party schema the recovery journal.
- **Graph lifetime:** the synchronization talks distinguish mutual exclusion, pointer publication and eventual reclamation.[68][69] Prepare a replacement off-thread, publish at an agreed sample boundary, retire the old graph only after its last reader has acknowledged it. Never reclaim large buffers or wait for a plug-in on the device callback. A process boundary limits crashes, not filesystem access or missed deadlines.

## Where the alpha will get in the way

These are static observations of the working tree containing desktop 0.3.0-alpha.1, not claims about the old browser editor or the contents of the last commit.

| Current path | Consequence and proposed change |
| --- | --- |
| [Session, Clip, Track and Manifest](../desktop/src/session.rs#L34) — a track holds one media object; clips only store start, offset and length. [Open](../desktop/src/session.rs#L359) expects non-empty lanes with embedded media. | Different takes on one track, empty arrangement scaffolds, linked content and nested phrases need a new document revision. Migrate old sessions to independent placements referencing immutable media. Preserve original bytes and provide Save As; do not silently reinterpret old overlaps as take choices. |
| [Grid](../desktop/src/ui.rs#L710) uses a floating-point snap calculation; [Transport](../native/src/transport.rs#L69) advances integer frames and wraps a selected range. [Graph](../desktop/src/audio.rs#L49) currently sets a whole-song loop. | Keep the frame transport. Add range selection, explicit time domain and a single tempo map shared by drawing, record, launch and export. A change to the snap grid alone is not warping. |
| [Playback](../desktop/src/audio.rs#L287) renders ahead into 4,096 stereo frames; [output](../desktop/src/audio.rs#L230) consumes completed frames. Strip updates use indices and an unbounded worker channel. | At 48 kHz the queue capacity represents about **85.3 ms** of already mixed audio when full, not measured end-to-end latency. A new command cannot change those frames. Prefetch source audio, not a long irrevocable mix. Separate coalescible knobs from ordered launch/record events. Report the earliest writable frame and any deferral. |
| [Record](../desktop/src/ui.rs#L392) starts backing and capture separately; [take writer](../desktop/src/audio.rs#L432) syncs audio periodically. | Starting both at the same cursor does not align devices. Record a stream epoch, observed offsets, gaps and durable take extents. Add a guided physical loopback and a recover-to-copy action before trusting long overdubs.[10][11][27] |
| [Graph construction](../desktop/src/audio.rs#L59) selects one insert, no automation or sends. [Source reads](../desktop/src/audio.rs#L124) add overlapping placements; [export](../desktop/src/audio.rs#L156) uses the same graph. | Keep graph reuse. Select active sources **before** mixing. Compile fades, comp choices and ownership separately from input summation. Define tails and stem taps. Raw tracks are not processed stems.[42] |

## First playable milestone: one fill over a moving song

1. **Prepare.** Import drums and bass. Select four bars. Loop just the selection. Duplicate the drums into a slot and make a variation. Copy is independent by default; **Link** shows every sibling; **Make independent** detaches only this placement. No second media copy. A selected clip is not necessarily the audible clip.
2. **Perform.** Keep the timeline visible beside slots on the same track rows. Label each row **Timeline**, **Queued → beat**, **Slot**, or **Stopped**. Show pending action separately from current owner. Holding a fill changes only drums. Release rejoins at the current musical position, not at the point of departure. A separate **Return all** works without changing views. Scene entries explicitly say play, stop or leave unchanged.
3. **Capture.** Distinguish **Record input** from **Capture performance**. Record applied transitions and their exact source phase, duration, content revision and tempo map, not UI click times. Pin to independent placements by default so subsequent edits to a pad cannot rewrite a take. Let the user deliberately link later. Consolidate a range into a new scene including leading rests; preserve the originals.
4. **Recover and deliver.** One gesture or captured pass is one undo. Save, quit, reopen offline, alter a single fill and export. A crash halfway through should offer a new recovered copy, name any missing media or disabled device, and keep the last saved project intact.

### Rules for the implementation

- A launch request carries track ID, slot/content revision, transport epoch, quantization, phase policy, release policy and press ID. The scheduler resolves it against the **first unrendered** frame. Reject stale epochs. Never let a late pad release cancel a newer launch. If released before activation, cancel a momentary request. On disconnect release only that controller's holds. Never auto-restart recording.
- Keep one active owner per track plus a pending change. When the next boundary lies within a block, split at that sample. An event at the exclusive end belongs to the next block. For a scene, prepare all affected tracks first. If one is unavailable, keep the previous owners and visibly defer the whole scene or cancel; never record a phantom switch. On a seek, invalidate old read-ahead. Track repeated passes with a monotonic counter, not just a modulo position.
- Keep ordinary **mute** independent of ownership. Specify whether a send is pre-mute. Preserve effect history through source changes and define the seam fade separately. At export choose saved arrangement or explicitly captured performance. Warn if live overrides have not been captured.

### A reference test that runs today

[Desktop audio test: arranged fill](../desktop/src/audio/tests.rs#L72) encodes the **expected arrangement** directly, with unique source-frame markers on the left and uninterrupted backing on the right. No controller, launcher, new file format or audio device is assumed. At 48 kHz, 127 BPM, 4/4, use `round(beat × 48,000 × 60 / 127)` from beat zero. The second bar starts at frame 90,709. Each transition below is deliberately inside a 256-frame block.

| Frame interval (end excluded) | Lead | Backing |
| --- | --- | --- |
| 0–113,386 | Timeline | Continuous |
| 113,386–136,063 | Fill, starting at source frame 22,677, not zero | Continuous |
| 136,063–158,740 | Return at the current frame | Continuous |
| 158,740–181,417 | Silence; no timeline bleed | Continuous |
| 181,417–204,094 | Explicit return | Continuous |

The test checks every stereo frame against that rule, saves a self-contained project, drops the session, reopens it and compares the WAV samples exactly. Run `cargo test --locked --manifest-path desktop/Cargo.toml arranged_fill_returns_in_phase`. This proves the existing renderer can express this **prearranged, dry, single-source-per-track result**. It does not test live launch scheduling, click-free joins, different simultaneous sources on one track, latency or hardware. The next test should drive real commands at the same boundaries and compare their capture against this independent reference, including a deliberately late request, a read miss, a seek and repeated presses.

## Development order and release checks

| Step | What the musician should be able to do | Evidence required before calling it done |
| --- | --- | --- |
| 1. Trust a take | Choose I/O, meters and monitoring, set a loop, punch, slip-edit and crossfade, recover an interrupted session. | Reopen an old `.tcs` unchanged. Force exit mid-take and mid-save; preserve the last good project. Recheck physical loopback after a buffer or device change. Never silently move a headphone feed to main. |
| 2. Perform the fill | Use the same drum variation with a mouse or pad; keep the bass in time and capture the result. | Run the reference above via the installed editor at different block sizes. Test stop vs return, a late event, hot-unplug, a stuck key and scene rollback. Independently capture actual output. |
| 3. Finish a song | Comp multiple takes, edit grouped drums, warp a loop and export aligned stems. | Move a comp edge across a transient, undo it, close and reopen. Check group phase, missing takes, non-unity tempo, marker monotonicity and common stem bounds. Don't require nonlinear master processing to equal a sum of solo prints. |
| 4. Compose | Use an internal instrument, record and edit MIDI, velocities, expression, sustain and automation. | Test overlapping same-pitch notes, note zero after wrap, pedal across a cut, chase on seek and no stuck notes on disconnect. Verify touch releases to the old curve, latch continues, and write is explicitly armed. |
| 5. Mix and extend | Build the rumble patch, parallel buses and cue mix. Audition presets in place. Host a CLAP instrument and effect with saved state before expanding formats. | Impulse-test delay compensation and cue isolation. Cancel preview without changing the project. Kill, stall and restart a helper while recording. Preserve takes and open with devices offline. Verify each further format separately. |

Treat these as overlapping design constraints, not an instruction to postpone stable IDs or routing until the last step. Keep automatic recovery, real-device testing and the [hour-long acceptance run](native-daw.md#full-workstation-acceptance) as release gates. Do not make a modular editor, a network service or a specific controller a prerequisite for finishing a song.

## Video notebook

**Scope.** 53 relevant videos, including 30 focused on Bitwig. The other workstation examples are Ableton Live, REAPER, Ardour, FL Studio and Logic Pro. Cross-platform engineering talks are grouped separately. Excluded one music upload showing cover art rather than a workflow. Reviewed chronological samples from actual video streams (12 frames per title), with denser two-second sampling for the Bitwig capture and pad demonstrations. This was **not** continuous viewing or a critical listening test. Small controls and exact gestures between frames can be missed. Performance claims need independent measurement.

**Key:** V = sampled visuals, plus available titles, descriptions and chapters. C = also consulted timestamped captions (18 videos). S = also consulted local speech recognition: the 2013 interview, the CLAP discussion from about 1:33–7:39 and the Ardour interview from about 3:03:15–3:08:14. Automated text can get names and terms wrong. The caption service limited access partway through. Jump points are approximate entry points into a demonstration, not verbatim quotations or necessarily the exact frame sampled. Times are minutes:seconds, including long interviews. The final column is our proposed application, **not** a claim about a competitor's internals. The full titles, publishers and URLs follow below.

### Bitwig · making and performing

| Jump · review | Example | TrackCraft decision to test |
| --- | --- | --- |
| [7:03](https://www.youtube.com/watch?v=Vx20E5qvW6A&t=423s) · VC | The empty timeline fills in pieces beside three launch scenes. The player consolidates the phrase and drags it back.[19] | Return a selected time range to a fresh scene, preserving rests and original slots. |
| [1:42](https://www.youtube.com/watch?v=lniO-QQCdI8&t=102s) · VC | The alternate pad gesture uses legato and returns on release. The pad view and on-screen grid are visible together later.[20] | Keep launch time, phase and release behavior independent; identify the press that owns a release. |
| [12:07](https://www.youtube.com/watch?v=SGaaDoVT73Q&t=727s) · VC | Astevall turns finished projects into stems, loops and hits; kick and bass occupy predictable positions.[34] | Export a performance set with stable roles, common start and reusable pad layout. |
| [4:28](https://www.youtube.com/watch?v=oPfuib7-9Xw&t=268s) · V | A project settings view precedes keyboard performance and clip-slot capture.[44] | Show countdown, pending record, overdub and playing as different states. |
| [1:16](https://www.youtube.com/watch?v=BpM52m6sMZw&t=76s) · V | EtherLoops lays out a song skeleton before loading sounds.[48] | Allow empty sections, placeholder tracks and notes without a loaded instrument. |
| [2:30](https://www.youtube.com/watch?v=1arOd47TfCE&t=150s) · VC | Stimming advances a hardware sequencer by trigger, then experiments with swing at 4:08.[23] | Expose clock routing and groove strength separately from destructive quantization. |
| [2:09](https://www.youtube.com/watch?v=kyTe0JD5PZA&t=129s) · VC | A pre-fader drum feed supplies reverb while another path controls ducking. The rumble can survive a muted kick.[24] | Label tap position and mute behavior. Test the key and audible return separately. |
| [5:19](https://www.youtube.com/watch?v=31yIycss3kY&t=319s) · V | Sidechain shaping and a trigger choice appear in the device area.[52] | Distinguish a tempo-driven envelope from actual signal-triggered ducking. |
| [3:20](https://www.youtube.com/watch?v=U5HxdO4piZk&t=200s) · VC | The instructor checks the input in the inspector before tracking guitar; later the recorded sound goes into a sampler.[32] | Let the take become a playable source without an export/import round trip. |
| [3:20](https://player.vimeo.com/video/554669371#t=200s) · V | Matching colors connect the large composite waveform to selected regions in the take lanes below.[71] | Use linked highlighting plus a take label and audition the seam in context. |
| [7:45](https://www.youtube.com/watch?v=YqAb49HtbdA&t=465s) · V | Slicing moves from an audio waveform to a playable drum layout and sequence.[45] | Keep slice markers editable and produce a beat-addressed reconstruction pattern. |
| [7:46](https://www.youtube.com/watch?v=qK8ZiMk5uRE&t=466s) · V | Yuri Urano keeps the source waveform visible while sampler stretch controls change.[47] | Audition alternatives on the same range without altering the source file. |
| [10:11](https://www.youtube.com/watch?v=11aNC1e6r9c&t=611s) · V | Controllers, event detail, devices and a Grid patch appear within one session.[57] | Use a common parameter model across hardware maps and devices. |
| [7:45](https://www.youtube.com/watch?v=-SfK288ZPdk&t=465s) · V | Dash Glitch moves among inspector, device view, clip recall and note editing.[43] | Expose searchable commands with current shortcuts and selection scope. |
| [4:18](https://www.youtube.com/watch?v=ogni-igXf4c&t=258s) · V | Shortcut configuration is followed by editing examples with on-screen key hints.[55] | Use one command registry for menus, hints and remapping; expose collisions. |

### Bitwig · editing and sound design

| Jump · review | Example | TrackCraft decision to test |
| --- | --- | --- |
| [2:27](https://www.youtube.com/watch?v=bOG3N9VMV3E&t=147s) · VC | A held knife shortcut temporarily replaces the editing tool and release restores it.[31] | Revert on focus loss as well as release; do not eat shortcuts in text fields. |
| [2:21](https://www.youtube.com/watch?v=kAyO6mTCdJo&t=141s) · V | The presentation moves from aliases to harmonic context, editors and automation clips.[59] | Preview affected siblings and offer make-independent before a shared edit. |
| [2:50](https://www.youtube.com/watch?v=V_P9pZATKIo&t=170s) · V | Repeated colored sections precede layered automation editing.[46] | Give linked and independent copies distinct commands and visible identity. |
| [7:34](https://www.youtube.com/watch?v=oGkJftXNMq4&t=454s) · V | A layered piano roll is followed by step input and expression editing.[60] | Ghost other parts and clearly identify the writable layer and per-note targets. |
| [2:54](https://www.youtube.com/watch?v=ZnE_NGKgRmc&t=174s) · VC | Highlighting changes with harmonic context in a multicolored piano roll.[30] | Keep scale highlighting, input constraint and retuning existing notes separate. |
| [2:10](https://www.youtube.com/watch?v=02d9R7Sgi_Y&t=130s) · VC | A curve is reused between lanes and the launcher, then saved for another use.[29] | Store shape separately from destination, units and range. |
| [2:30](https://www.youtube.com/watch?v=uozvhulvXN8&t=150s) · V | The editor moves from shaped curves to stepped and scattered points.[54] | Store the result of a gesture or its deterministic seed. Undo the whole stroke. |
| [1:34](https://www.youtube.com/watch?v=sp-Nc90fyCw&t=94s) · VC | One modulator can target multiple controls. Later the example varies the sound of individual notes.[33] | Record base, depth and scope; do not repeatedly overwrite the base knob. |
| [0:10](https://www.youtube.com/watch?v=-wHHbV8Zw4g&t=10s) · V | The close-up of modules and wires pulls back to a patch in the workstation.[22] | Make a patch a device, not another kind of project. |
| [0:45](https://www.youtube.com/watch?v=pbQ242twQwA&t=45s) · V | The demo moves from browsing to envelope shaping, alternate launch and mixer controls.[70] | Preview a device in context and restore the prior state exactly on cancel. |

### Bitwig · origins and fault handling

| Jump · review | Example | TrackCraft decision to test |
| --- | --- | --- |
| [4:15](https://www.youtube.com/watch?v=qeH0i-M0tC0&t=255s) · VS | In a pre-release interview, Dom describes modular tools already used to construct devices internally.[58] | Build reusable primitives before exposing a patch editor; separate roadmap from release. |
| [2:00](https://www.youtube.com/watch?v=46D2K7HR9yY&t=120s) · VC | Johanson demonstrates hardware control and modulation, then moves between touchscreen and device controls.[21] | Share target IDs across mouse, touch and controller input. |
| [6:38](https://www.youtube.com/watch?v=KZJaM43aHB4&t=398s) · VC | The retrospective contrasts devices and external modulation across versions.[37] | Use the release history, not recollection, for when a feature shipped. |
| [2:38](https://www.youtube.com/watch?v=DVqujtc6ahE&t=158s) · VC | The demonstration pairs hosting settings with process lists and explains shared manufacturer groups.[36] | Show exactly which other instances a failed worker would affect. |
| [1:55](https://www.youtube.com/watch?v=GRNzPc3UpYg&t=115s) · V | The plug-in demonstration shows different hosting policies inside settings.[61] | Make failure scope readable before opening a risky project. |

### Other workstations · alternative solutions

| Jump · review | Example | TrackCraft decision to test |
| --- | --- | --- |
| [2:59](https://www.youtube.com/watch?v=OaQpybm5Pcw&t=179s) · VC | After recording the improvisation the musician explicitly hands playback back to Arrangement.[25] | Make the audible source obvious; switching views must not switch sound. |
| [2:31](https://www.youtube.com/watch?v=tlsRVC72hx4&t=151s) · V | A long waveform gives way to magnified transients and marker edits.[38] | Offer pin, audition, reset and undo; distinguish a warp from moving the entire clip. |
| [3:54](https://www.youtube.com/watch?v=uSzDKw-GFIU&t=234s) · V | Live uses lanes both for waveform passes and MIDI takes.[64] | Transfer the selection model, but repair note and pedal boundaries, not audio crossfades, for MIDI. |
| [8:23](https://www.youtube.com/watch?v=t-B2aUO1T-c&t=503s) · V | Keyboard performance gives way to a captured MIDI phrase and loop adjustment.[65] | Offer opt-in bounded MIDI history and adjustable loop edges; do not silently record microphones. |
| [3:12](https://www.youtube.com/watch?v=jHgu633GoRY&t=192s) · VC | Swipes select phrases across takes; the top lane shows the result and the original lanes can be hidden.[26] | Store selections as intervals. Collapsing a lane must not commit the comp. |
| [8:00](https://www.youtube.com/watch?v=844Q6PXNJOE&t=480s) · V | Colored vertical ranges align across a stack of drum tracks.[39] | Make grouped comp cuts atomic across microphones, including their fades. |
| [3:56](https://www.youtube.com/watch?v=FEN5SojMGuU&t=236s) · V | REAPER alternates between take lanes, a composite and a collapsed track.[50] | Cycle the selected phrase even in compact view; restore the same selection on expand. |
| [7:21](https://www.youtube.com/watch?v=HZcXZ9kEJbY&t=441s) · VC | After a loopback comparison, the presenter enters a residual correction and repeats the recording.[27] | Measure twice; save the residual by route, rate and buffer, never a tutorial value. |
| [4:28](https://www.youtube.com/watch?v=5Y2xFmGkakw&t=268s) · V | The lesson shows interface hardware, a mixer and software monitoring settings.[56] | Explicitly distinguish direct, software and wet-only monitoring to avoid doubling. |
| [2:05](https://www.youtube.com/watch?v=qL7qRzFGrkI&t=125s) · V | A compressor window and channel controls stay in context in the short sidechain workflow.[40] | A drop should propose a labeled sidechain route, not add the key to the main mix. |
| [5:57](https://www.youtube.com/watch?v=oAfF6lNlMQk&t=357s) · V | The matrix walkthrough adds connections for buses, sends and a headphone mix.[51] | Show destination, channel pair, tap and meter; prevent cue fallback to master. |
| [3:04](https://www.youtube.com/watch?v=_0STvJs3En8&t=184s) · V | The recovery walkthrough goes from project opening to the FX list.[41] | Offer open-with-devices-offline and selective retry separately from crash-journal recovery. |
| [6:44](https://www.youtube.com/watch?v=7HAemzetTIo&t=404s) · V | The mix, render dialog and reimported tracks are shown in a raw-track versus stems lesson.[42] | Offer named tap points and print a manifest of inclusions and exclusions. |
| [10:28](https://www.youtube.com/watch?v=bfTAKv4htDE&t=628s) · VC | Ardour exposes fade handles at region corners; later a processor moves before a fader.[28] | Give fades a direct handle and show signal order, including the fader. |
| [1:12](https://www.youtube.com/watch?v=DEFFplnYbxA&t=72s) · V | Ardour moves from note editing to cue recording and region operations.[49] | Let a performance slot and timeline region share editing tools. |
| [183:32](https://www.youtube.com/watch?v=ZndTAbjPqm0&t=11012s) · VS | Davis distinguishes audio time from musical time and describes a first-note failure at a region edge.[67] | Test note zero on every seek and repeat, not only steady playback. |
| [0:35](https://www.youtube.com/watch?v=VK_-lw5tx40&t=35s) · V | The pattern variation example moves between the FL Studio playlist and piano roll.[62] | Make unique should copy musical content, not duplicate the audio asset. |
| [4:22](https://www.youtube.com/watch?v=TteM620dXTs&t=262s) · V | Logic presents vocal takes under a composite; the walkthrough separates editing, flattening and fading.[63] | Require an explicit commit action and preserve a reversible original. |

### Engineering · protocols and real-time design

| Jump · review | Example | TrackCraft decision to test |
| --- | --- | --- |
| [7:26](https://www.youtube.com/watch?v=9kuP87ZMHJo&t=446s) · VC | Bique distinguishes parameter modulation from changing state, then discusses host thread pools.[35] | Negotiate capabilities; keep unsupported expression visible and budget parallel work. |
| [1:33](https://www.youtube.com/watch?v=BrLdgemE92Q&t=93s) · VS | The developers discuss Linux porting, portability and a usable interface as motivations for CLAP.[53] | Keep the host adapter narrow and test it against the published ABI. |
| [0:34](https://www.youtube.com/watch?v=B2mywWyI9es&t=34s) · V | The demonstration shows modulation alongside controls that can still be adjusted.[66] | Draw the current effective range without moving the stored base. |
| [9:48](https://www.youtube.com/watch?v=DHx9kv74Mlc&t=588s) · V | The talk compares synchronization choices, including a try-lock path and spin strategies.[68] | A UI-held resource must not gate the device callback. Test stalled writers. |
| [12:45](https://www.youtube.com/watch?v=7fKxIZOyBCE&t=765s) · V | Pointer replacement and deferred reclamation are treated as separate concerns.[69] | Acknowledge the last reader before freeing the previous graph off-thread. |

## Sources

[1] https://www.bitwig.com/modern-foundations — Bitwig — The Modern Foundations of Bitwig Studio
[2] https://www.bitwig.com/userguide/latest/acquiring_and_working_with_launcher_clips — Bitwig guide — Launcher clips
[3] https://www.bitwig.com/userguide/latest/working_with_audio_events — Bitwig guide — Audio events
[4] https://www.bitwig.com/userguide/latest/vst_plug-in_handling_and_options — Bitwig guide — Plug-in handling and options
[5] https://www.bitwig.com/learnings/plug-in-hosting-crash-protection-in-bitwig-studio-20 — Bitwig — Hosting and crash protection
[6] https://www.bitwig.com/learnings/five-must-know-features-in-bitwig-studio-6-443 — Bitwig — Five features in 6
[7] https://www.bitwig.com/userguide/latest/automation — Bitwig guide — Automation
[8] https://www.bitwig.com/stories/10-years-of-bitwig-studio-305 — Bitwig — Release history
[9] https://www.bitwig.com/about — Bitwig — About
[10] https://manual.ardour.org/synchronization/latency-and-latency-compensation — Ardour — Latency and compensation
[11] https://manual.ardour.org/sessions-tracks/sessions/audiomidi-setup — Ardour — Device setup
[12] https://www.ableton.com/en/manual/session-view — Live manual — Session view
[13] https://raw.githubusercontent.com/bitwig/dawproject/ee4dcdde75940f30e14e55401a26955a58b8322b/README.md — Pinned README.md — dawproject
[14] https://raw.githubusercontent.com/bitwig/dawproject/ee4dcdde75940f30e14e55401a26955a58b8322b/Project.xsd — Pinned Project.xsd — dawproject
[15] https://raw.githubusercontent.com/free-audio/clap/e0657772aac32bb40ab383d9bc2e342ee77aab6a/include/clap/events.h — Pinned events.h — clap
[16] https://raw.githubusercontent.com/free-audio/clap/e0657772aac32bb40ab383d9bc2e342ee77aab6a/include/clap/ext/thread-check.h — Pinned thread-check.h — clap
[17] https://raw.githubusercontent.com/free-audio/clap/e0657772aac32bb40ab383d9bc2e342ee77aab6a/include/clap/process.h — Pinned process.h — clap
[18] https://www.bitwig.com/userguide/latest/triggering_launcher_clips_0 — Bitwig guide — Triggering Launcher clips
[19] https://www.youtube.com/watch?v=Vx20E5qvW6A — Bitwig — Getting Started: Bitwig Studio's Arranger and Clip Launcher
[20] https://www.youtube.com/watch?v=lniO-QQCdI8 — Bitwig — Bitwig Studio 5's Live Performance Features
[21] https://www.youtube.com/watch?v=46D2K7HR9yY — Synthtopia — Bitwig Studio 2 Sneak Preview with Claes Johanson
[22] https://www.youtube.com/watch?v=-wHHbV8Zw4g — Bitwig — Bitwig Studio 3: Enter The Grid
[23] https://www.youtube.com/watch?v=1arOd47TfCE — Bitwig — How It’s Done: Drum and Groove Design in Bitwig
[24] https://www.youtube.com/watch?v=kyTe0JD5PZA — Bitwig — How It’s Done in Bitwig: Unlocking the Rumble Trick
[25] https://www.youtube.com/watch?v=OaQpybm5Pcw — Ableton — Learn Live: Moving between Session and Arrangement Views
[26] https://www.youtube.com/watch?v=jHgu633GoRY — REAPER Mania — What's New in REAPER 7 - Part 1 - Track Lanes & Comping
[27] https://www.youtube.com/watch?v=HZcXZ9kEJbY — REAPER Mania — Adjusting Recording Latency (Loopback Test) in REAPER
[28] https://www.youtube.com/watch?v=bfTAKv4htDE — unfa🇺🇦 — Ardour 6 Quickstart (recording, editing, mixing and exporting)
[29] https://www.youtube.com/watch?v=02d9R7Sgi_Y — Marula Music — Bitwig 6.0 Automation is nuts...
[30] https://www.youtube.com/watch?v=ZnE_NGKgRmc — Polarity Music — The BIG Change in Bitwig 6 That Users Were Begging For
[31] https://www.youtube.com/watch?v=bOG3N9VMV3E — Bitwig — High-Level Editing in Bitwig Studio 6
[32] https://www.youtube.com/watch?v=U5HxdO4piZk — Bitwig — Getting Started: Recording Audio in Bitwig Studio
[33] https://www.youtube.com/watch?v=sp-Nc90fyCw — Bitwig — Getting Started: Modulation Basics
[34] https://www.youtube.com/watch?v=SGaaDoVT73Q — Superbooth Berlin — BITWIG - Gesprächskonzert SUPERBOOTH23
[35] https://www.youtube.com/watch?v=9kuP87ZMHJo — ADC - Audio Developer Conference — An Introduction to CLAP, a New Plug-In Standard - Alexandre Bique - ADC23
[36] https://www.youtube.com/watch?v=DVqujtc6ahE — XNB — Plug-in Hosting Modes, choosing how to crash more efficiently - Bitwig
[37] https://www.youtube.com/watch?v=KZJaM43aHB4 — orangutan — The Entire History of Bitwig Studio
[38] https://www.youtube.com/watch?v=tlsRVC72hx4 — Ableton — Learn Live: Warping clips
[39] https://www.youtube.com/watch?v=844Q6PXNJOE — REAPER Mania — Multi Track Drum Recording and Comping in Lanes in REAPER 7
[40] https://www.youtube.com/watch?v=qL7qRzFGrkI — REAPER Mania — Drag and Drop Sidechains in REAPER
[41] https://www.youtube.com/watch?v=_0STvJs3En8 — REAPER Mania — Recovery Mode in REAPER
[42] https://www.youtube.com/watch?v=7HAemzetTIo — REAPER Mania — Multi Track Files vs Stems in REAPER
[43] https://www.youtube.com/watch?v=-SfK288ZPdk — Dash Glitch — 10 Tips And Tricks For Bitwig!
[44] https://www.youtube.com/watch?v=oPfuib7-9Xw — Mattias Holmgren — Get started with LIVE LOOPING in Bitwig Studio (tutorial)
[45] https://www.youtube.com/watch?v=YqAb49HtbdA — Quanta — Learn Bitwig 4.4 | Slicing/ Chopping Audio Samples & Drum Loops | In-depth
[46] https://www.youtube.com/watch?v=V_P9pZATKIo — Odo Sendaidokai — Bitwig Studio 6: An Overview of Alias Clips, Automations, and Modulations | EN
[47] https://www.youtube.com/watch?v=qK8ZiMk5uRE — Yuri's Sound Lab — Bitwig 6.1 | Spectral & Fragments — New Sampler Stretching Modes
[48] https://www.youtube.com/watch?v=BpM52m6sMZw — EtherLoops — Ambient Track in Bitwig — Stock Devices Only, Arrangement First
[49] https://www.youtube.com/watch?v=DEFFplnYbxA — Ardour — What's New in Ardour 9.0
[50] https://www.youtube.com/watch?v=FEN5SojMGuU — REAPER Mania — Track Lanes - Advanced - Part I in REAPER 7
[51] https://www.youtube.com/watch?v=oAfF6lNlMQk — REAPER Mania — The Routing Matrix in REAPER
[52] https://www.youtube.com/watch?v=31yIycss3kY — Balroj Music — How to SIDECHAIN FAST in Bitwig Studio: Modulators are your friends.
[53] https://www.youtube.com/watch?v=BrLdgemE92Q — sonicstate — Lets Talk CLAP - the new Plug-in Format, With the Developers
[54] https://www.youtube.com/watch?v=uozvhulvXN8 — Yuri's Sound Lab — Bitwig 6 Automation Editing Basics (Faster Workflow) – Part 2
[55] https://www.youtube.com/watch?v=ogni-igXf4c — Yuri's Sound Lab — Essential Shortcuts in Bitwig (+ How to Customize Them)
[56] https://www.youtube.com/watch?v=5Y2xFmGkakw — REAPER Mania — Direct Monitoring (Zero Latency) in REAPER
[57] https://www.youtube.com/watch?v=11aNC1e6r9c — Bitwig — Modern Workflows, New Possibilities: An Introduction to Bitwig Studio
[58] https://www.youtube.com/watch?v=qeH0i-M0tC0 — sonicstate — WNAMM13: The State of Bitwig - Video
[59] https://www.youtube.com/watch?v=kAyO6mTCdJo — sonicstate — Bitwig 6.0 Update - 5 New Features - Presentation
[60] https://www.youtube.com/watch?v=oGkJftXNMq4 — Sonic Strategist Society — The Bitwig 6 Piano Roll is SO GOOD! (Deep Dive Tutorial)
[61] https://www.youtube.com/watch?v=GRNzPc3UpYg — Bitwig — Plug-in Hosting & Crash Protection (Bitwig Studio Key Feature)
[62] https://www.youtube.com/watch?v=VK_-lw5tx40 — Jon Audio — Make Unique Patterns Piano Roll | Quick Tips #7 | FL Studio
[63] https://www.youtube.com/watch?v=TteM620dXTs — MusicTechHelpGuy — Logic Pro 11 - #14 Quick Swipe Comping, Edits & Fades
[64] https://www.youtube.com/watch?v=uSzDKw-GFIU — Ableton — Learn Live: Comping
[65] https://www.youtube.com/watch?v=t-B2aUO1T-c — MusicTech — Ableton Live Tutorials: Creating Ideas with Capture MIDI
[66] https://www.youtube.com/watch?v=B2mywWyI9es — u-he — Introducing CLAP, the new open standard for audio plug-ins and hosts
[67] https://www.youtube.com/watch?v=ZndTAbjPqm0 — unfa🇺🇦 — Paul Davis, the creator of Ardour (unfa live interview 2022-10-02)
[68] https://www.youtube.com/watch?v=DHx9kv74Mlc — The Audio Programmer — Timur Doumler - Using Locks in Real Time Audio Processing, Safely
[69] https://www.youtube.com/watch?v=7fKxIZOyBCE — ADC - Audio Developer Conference — Thread Synchronisation in Real-Time Audio Processing With RCU (Read-Copy-Update) - Timur Doumler ADC
[70] https://www.youtube.com/watch?v=pbQ242twQwA — sonicstate — NAMM 2023 - Bitwig Version 5
[71] https://player.vimeo.com/video/554669371 — Bitwig — Comping in Bitwig Studio 4
[72] https://raw.githubusercontent.com/Ardour/ardour/6684a80d1d01215b3f431dd62d3ad640cc5f42c9/libs/temporal/temporal/types.h — Ardour 7.0 — Temporal time domains, lines 104–108
[73] https://raw.githubusercontent.com/Ardour/ardour/6684a80d1d01215b3f431dd62d3ad640cc5f42c9/libs/ardour/triggerbox.cc — Ardour 7.0 — Trigger scheduling, lines 949–1031
