# Findings from a baseline run on a cloud build machine

Written on 30 December 2026. The program source tested is that of commit
`35040fc`; the commits on this branch change no program code and no tests.

The merge gate itself is finished on the branch `ci/merge-gate`. The gate
scripts, workflow and start hook on this branch are an earlier parallel attempt
that never ran on the hosted runners. Do not merge them; only this file matters.

## The machine

- 4 cores at 2.1 GHz, 15 GB of memory, no swap, about 60 GB of free disk.
- Everything runs as root in a container. That matters, see the plug-in test.
- Rust 1.100.1 with clippy was already installed.

## Checks

One at a time, on an otherwise idle machine, with the commands of `CLAUDE.md`.

| Check | Result | Time |
|---|---|---|
| Skia suite, release, ignored tests included | 2,665 passed, 2 failed, 0 ignored | 44 min 10 s |
| Clippy for Skia, Rust 1.100.1 | fails | 1 min 23 s |
| Classic suite, debug, in one command | 1,663 passed, 1 failed, 27 ignored | 75 min 11 s |
| Native crate, with its build | 27 passed | 11 s |
| Python tool tests, as in `35040fc` | 25 passed | 2 s |

Cold build times, not part of the times above:

| Step | Time |
|---|---|
| Fetch the crates for Skia, then for Classic | 4.5 s, 2.2 s |
| Release build of the Skia tests | 6 min 34 s |
| Debug build of the Classic tests | 2 min 0 s |

Clippy stops with 269 errors for the test build and 206 for the program, which
overlap. Most ask for another form of `chunks_exact` with a constant size, which
older versions do not ask for. The gate on `ci/merge-gate` pins 1.96.1, and
clippy passes there on the hosted runners. I did not run 1.96.1 here.

`every_device_sounds_as_it_did_before_it_got_more_settings`, known to depend on
the machine's arithmetic, passed here: 216 of 264 sounds were the same to the bit.

## Failure 1: the organ speed test

`audio::instruments::tests::sixty_four_voices_render_faster_than_they_play`
(`desktop/src/audio/instruments/tests.rs`). Fails in the Skia suite, and alone
3 times out of 3. In the debug build the test does not check the speed.

The organ with 64 voices must be more than 4 times as fast as real time:

| Where | Organ speed |
|---|---|
| This machine, in the suite | 2.3 |
| This machine, alone, three runs | 1.9, 2.0, 2.0 |
| Hosted runner, runs 1 and 2 (*) | 9.8, 9.0 |
| Hosted runner, runs 3 and 4 (*) | 2.4, 2.2 |
| Hosted runner, run 5, in all three runs alone | 2.2 |

(*) As reported by the session that works on `ci/merge-gate`. I read the log of
run 5 myself.

- It is not load: the figure is the same alone on an idle machine.
- The results fall into two groups, about 2 and about 9, with nothing between.
  The other instruments in the test pass their limits on this machine and in
  run 5. So the organ in particular is slow on some kinds of processor.
- The cause is not known. I did not profile it.
- The gate is red or green depending on which runner it gets, until the organ is
  made faster there or the maintainers decide otherwise about the test.

## Failure 2: the plug-in sound test

`audio::plugins::separation_tests::the_sound_is_the_same_wherever_plugins_run`
(`desktop/src/audio/plugins/separation_tests.rs`). Fails here in both suites, and
alone 3 times out of 3 in the release build. It passes on the hosted runners.

What goes wrong: live play differs from the export in one or two single blocks
of 256 frames, at another place and in another arrangement of processes each
time. All other blocks are equal.

Measured in a throwaway copy with extra messages in `Lease::block`
(`desktop/src/audio/plugins/live.rs`), debug build, the test alone:

- The lost block is a missed deadline. The test allows 100 ms per block, and the
  plug-in's process answered after more (103.5 and 102.4 ms when we gave up).
- With 5 s allowed instead of 100 ms, the sound was right in 8 runs of 8. The
  answers that were late took between 20 and 130 ms.
- With and without the right to real-time priority, 10 runs each, taken in turn:

| | Blocks later than 20 ms | Failed runs |
|---|---|---|
| Root, as the container is | 27 | 3 of 10 |
| Root without the right to raise priority | 0 | 0 of 10 |

The release build of the Skia suite also passed this test 3 times out of 3
without that right.

What explains it: `prefer` in `desktop/src/audio/pool.rs` asks for real-time
priority for the threads that mix. An ordinary user is mostly refused; root is
not. The plug-ins' processes appear to have ordinary priority, so they have to
wait while real-time threads keep the cores busy. The measurements show that the
right to raise priority makes the difference. That mixing threads hold the
plug-ins' processes off the cores is my conclusion from that and from the code;
I did not trace the scheduler.

### What it could mean for users

Not tested, only a possibility: where the system grants real-time priority, as
many set-ups for audio work do, a plug-in in a process of its own could be held
up by the very threads that wait for it. Outside tests the mix waits only 20 ms
for a late block, so a stall as long as those here would lose a block and be
heard as a dropout. The test renders as fast as it can, which keeps the cores
much busier than normal playback, so it may be rare or absent in real use.

Worth checking in the program:

1. Play a song with several plug-ins in processes of their own on a system that
   grants the priority, and watch the count of missed blocks.
2. See whether the threads that play plug-ins in the other processes should get
   the same priority as the mix, or whether the mixing threads spin too long
   while they wait.

This is a possible fault in the program. The test should not be loosened for it.

## For a later session on such a machine

- To run a check without the right to real-time priority, as on the hosted
  runners, put this in front of it:

  ```
  setpriv --bounding-set=-sys_nice --inh-caps=-sys_nice xvfb-run -a cargo test ...
  ```

  I used it for the plug-in test only, not for a whole suite. If you use it, say
  so in the report, because it hides the behaviour described above.
- The Classic debug suite does finish in one command, but takes longer than a
  command in the foreground may. Start long suites in the background, with their
  output in a file outside the repository, and build nothing else meanwhile.
- The release build of the Skia tests was seen using 5.7 GB of memory. Two such
  builds at once are a risk with 15 GB and no swap.
- This version of cargo puts build output under
  `target/release/build/<package>/<hash>/` and has no `target/release/deps`.
  Take paths from cargo's output instead of guessing them.
- Some plug-in tests start the test program again, and it prints a
  `test result:` line of its own. A script that adds up all such lines counts
  too many; only the last line of each test program counts.
- The start hook as found in `35040fc` worked: it set the commit identity and
  installed the missing system packages in about 2 seconds.

## Faults seen in `package.py`

- The source archive leaves out 35 files that are in the repository, among them
  the help texts, controller scripts and preset fixtures. The program includes
  some of them when it is compiled, so it cannot be built from that archive.
- It looks for the licence file of the Skia binaries in cargo's older folder
  layout. With 1.100.1 that file is somewhere else, so packaging should fail
  there. I read this from the code and the folders; I did not run it that far.

## Not done here

- The browser and packaging checks (`tests/check.mjs`, `tests/bridge.py`,
  `tests/distribution.py`, `tests/room.py`) and full packaging.
- Nothing was tried on real audio hardware or by ear.
