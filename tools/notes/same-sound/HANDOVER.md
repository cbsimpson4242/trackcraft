# The same sound on every machine: hand-over notes

Working notes, to be deleted before this branch is released. Starting commit:
`06dd65a`. There is no patch of half-done work: everything is in the commits.

## Commits

| Commit | What |
|---|---|
| `dcb1ab6` | The source package takes every file that git tracks |
| `35cbde7` | `audio::exact`, all of `sound/colour.rs` moved to it, guard and pin tests |
| `c7825cd` | Eight entries of `kept.json` recorded again |
| `adb2fd3` | Three studio tests run on a larger stack |
| `2e190f9` | Lint settings for the new files, no change of behaviour |

## Item by item

### 1. Different samples on different machines

Done and verified (see "What ran"):

- The cause of the one failing sound test, with proof (below).
- `desktop/src/audio/exact.rs`: sin, cos, tan, atan, atan2, exp, exp2, exp_m1,
  ln, ln_1p, log2, log10, log, powf, tanh, asinh, cbrt and hypot for `f32` and
  `f64`, as methods with an `x` in front (`x.xsin()`).
- `desktop/src/audio/sound/colour.rs` (saturator, folder, amp): all 14 calls.
- `kept.json` recorded again: 8 of 264 entries moved, by at most -126.4 dB of
  full scale over everything they play (-144.5 dB in the stored samples).
- `exact/tests.rs` with `exact/tests/known.rs` pins the bits of every function.
  `exact/calls.rs` searches `desktop/src/audio*` and `desktop/src/session*`.

Started, and the greater part is missing: 632 calls in 108 files of audio and
session still go to the system: 525 are heard, 59 decide something before it
sounds, 48 are only shown. `native/src` has 25 more, 22 of them in `dsp.rs` and
`render.rs`, on the path of the sound. `calls-that-remain.md` has every one of
these with file, line and function. The display code (`skia-studio/src` 104,
`desktop/src/ui` 3, `desktop/src/workstation.rs` 1) is not in that list; nobody
hears it. So **projects can still sound different by rounding on two machines**
wherever they use anything but the three devices above. Even the amp still
depends on it: its cabinets go through `sound/fft.rs`, its tone controls
through the filters.

Not started:

- A guard for `native/src`.
- `library()` in `sound/checks/kept.rs` and `maths()` in
  `instruments/before_tests.rs` decide whether to compare to the bit. They do
  not try every function (`library()` has no asinh, log2, log10, atan, hypot,
  nor `f32` tan). Once all calls are taken over, both can go, and the tests can
  always compare to the bit.

### 2. Files missing from the source package

Done and verified. Git tracks 945 files and the archive held 915: 19 texts of
the help, 5 `.script` files, 5 `.tcpreset` files and
`desktop/src/session/sequence/compat.txt` were missing. The rule was a list of
endings. Now it is every file that git tracks but those in `LEFT_OUT` of
`tools/sources.py`, which is empty. `tools/tests/test_sources.py` runs the
packager and compares. The packager prints files that git does not know yet.

This folder is tracked, so it is packaged too until it is deleted.

### 3. The test that overflows its stack

Done and verified. It is the construction of the test, not the program: a
`Studio` takes 46,800 bytes over about 60 fields, none of them dominating, and
an unoptimized function keeps several copies of each one it makes.
`every_control_is_described_and_every_description_is_used` has a frame of
1.69 MB and needs between 2.6 and 3 MB; a test's thread has 2 MB. The largest
frame in the program is 0.5 MB (`tab_show`), on a main thread of 8 MB.

Two more tests overflowed for the same reason and are fixed alike:
`every_earlier_key_still_does_the_same_in_the_same_place` and
`unsaved_work_is_offered_after_a_crash_and_saves_to_its_own_file`. All three
run on 8 MB through `with_room` in `studio/command_tests.rs`. Every other test
with a frame above 0.5 MB passed on the default stack. The whole debug suite of
`skia-studio` has not been run.

### 4. The race in `a_change_and_a_block_never_overlap`

Nothing to do: `48c53f8`, before the starting commit, already waits for the
thread. It passed alone 20 times out of 20.

## Why the sound differs

Three things change the last bit of a function such as `sin`:

1. **The version of the system's maths library.** From one version to the next
   the double sinh, cosh and tanh changed in 9 to 26% of 400,000 inputs.
2. **The processor.** The library picks other code where a processor can
   multiply and add in one step. With that switched off, 18 double functions
   changed by 1 to 3 units in the last place; single ones did not
   (`library-variants.txt`).
3. **The standard library of the compiler.** `f32::asinh` is a formula of its
   own there, over the system's `hypotf` and `log1pf`.

The failing test, `every_device_sounds_as_it_did_before_it_got_more_settings`,
was number 3. Of its 264 sounds 263 were the same to the bit on this build
machine. The other, entry 141, is the saturator with its Diode curve, the only
user of `asinh`. Proof: with nothing changed but `hypotf` and `log1pf`, so that
`asinh` came out correctly rounded, all 264 were the same (`probes/shim.c`).
Nine other formulas for it did not do that. `xasinh` gives those bits as well,
so entry 141 needed no new recording. That the build which recorded the file
had a correctly rounded `asinh` follows from this; that build itself was not
at hand.

The test noticed only by luck: `library()` does not try `asinh`, so it took the
two machines for equal and compared to the bit.

## Accuracy and speed

Against 200 bits of the true values (`accuracy.txt`, `probes/acc.rs`): `f64`
within one unit in the last place, but tan 2.05, exp_m1 2.14, tanh 2.67,
asinh 1.48 and atan2 1.40. `f32` within 0.501.

Speed (`speed-of-devices.txt`): over 98 devices and curves the median moved by
+1.2% in one set of runs and -0.6% in another. The default amp was at +5.8% and
+3.5%, and devices with no changed code at up to +8.0% and +7.1%. The machine
was busy both times. **Open:** measure amp, folder shape 1 and saturator curve
1 on a quiet machine. If one is slower by more than a few percent, make the
exact function faster; do not go back to the system.

## Rules for whoever goes on

- Convert a file completely or not at all, and change only the calls in it.
  `use crate::audio::exact::Exact;`, then `x.sin()` becomes `x.xsin()`.
- `f32` stays `f32`. Do not widen or reorder the arithmetic around a call.
- `sqrt`, `floor`, `round`, `%` and `powi` are left as they
  are: they are exact everywhere. `powi` is plain repeated multiplication; that was tested.
- Then run `cargo test nothing_new_that_sounds`. It names the file: lower its
  number in `LEFT`, or delete the line. A new call needs a reason there.
- Never change a result in `exact.rs`. Once released, projects depend on it.
  `exact/tables.rs` is written by `tools/exact_tables.py`; do not edit it.
- To record `kept.json` again, use the ignored test
  `write_the_kept_sounds_again` with `KEPT_AGAIN=<path>`, optimized, and copy
  the file over. It keeps the settings and refuses more than -120 dB. **Do not
  use `write_what_every_device_sounds_like` for this**: it draws new settings
  from the parameter lists of today and so would lose what older builds wrote.
- Other references have writers of their own (`before_tests.rs`,
  `modular/tests/compat.rs`, `stage_tests.rs`, `sequence/compat.rs`). State a
  bound for each file, and stop if one moves by more than rounding.
- The Tape curve has `|x|` to the power of 2.5 as `a * a * a.sqrt()`, which is
  exact arithmetic too and twice as fast.
- `exact` has `allow(dead_code)` in `audio.rs` because few devices use it yet.
  Take that away when all have callers.
- Where `wavetable/cut.rs`, `session/analysis.rs`, `onsets.rs` or `pitches.rs`
  are converted, what is found in a recording can change at a border. Compare
  what they decide, not only samples.
- A good order: `native/src/dsp.rs`, `sound/fft.rs`, `sound/filters.rs`,
  `sound/kit.rs` and `sound.rs` first, as many devices go through them; then
  `modular/`, the instruments, and the session.

Files shared with other work: `desktop/src/audio.rs` (one module line),
`sound/colour.rs`, `sound/checks/kept.rs` and `kept.json`, `package.py`,
`skia-studio/src/studio/command_tests.rs`, `saving_tests.rs`.

## What ran, and on which commit

| Check | Commit | Result |
|---|---|---|
| `skia-studio`, optimized, `--include-ignored` | `06dd65a` | 2,591 passed, 2 failed, 0 ignored |
| `desktop`, debug | `06dd65a` | 1,615 passed, 0 failed, 25 ignored |
| Tests of stored sounds and of `exact`, `desktop`, optimized | `c7825cd` | 204 passed, 0 failed, 5 ignored |
| The same, as on a processor without the joined step | `c7825cd` | 204 passed, 0 failed, 5 ignored |
| The same, under a newer maths library | `c7825cd` | 201 passed, 3 failed, 5 ignored |
| The three stack tests, `skia-studio`, debug, usual stack | `adb2fd3` | 3 passed |
| 31 more with large frames, the same way | `adb2fd3` | 31 passed |
| `python3 -m unittest discover -s tools/tests` | `adb2fd3` | 29 passed |
| `cargo check --locked --all-targets`, both editors | `2e190f9` | compile |
| `cargo clippy --all-targets -- -D warnings`, debug, both editors | `2e190f9` | nothing in new or changed files; older findings only |

The two failures at the start were the sound test above, and
`a_preset_of_hardware_takes_the_names_of_ports_along`, which is about timing and
passed alone three times out of three. The three under the newer library come
from how it was tried: a helper process starts the program again, and that did
not work through a separate loader. They did not reach any sound.

**Not run on the final commit:** the full suites of `skia-studio` and
`desktop`, the tests of `native`, and optimized clippy. Work was stopped before
them. `native` was not run at any commit.

Older lint findings, which this newer clippy reports and this branch leaves
alone, are in `older-lint-findings.txt`.
