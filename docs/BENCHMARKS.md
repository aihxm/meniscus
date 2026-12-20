# Benchmarks

The sections up to "Time" compare 2.0 and 2.5 at the desktop and were not repeated for 2.6. [Games](#games) is about 2.6.

Version 2.0 against version 2.5, measured on 20 December 2026 with the release builds, one after the other with the same script and the
same programs open, while nobody used the computer. Core i5-12400F, 16 GB, Radeon RX 6650 XT, one display 2560 x 1440 at 170 Hz and 100 %,
Windows 11 Pro build 26300. Memory comes from the Windows performance counters (`Working Set - Private`, `Working Set`,
`GPU Process Memory`), CPU time from the process, GPU load from the `GPU Engine` counters. CPU values are percentages of **one core**;
divide by 12 for this whole processor. The dock was set to stay visible.

## Memory

| State | 2.0 private | 2.5 private | 2.0 total | 2.5 total |
|---|---|---|---|---|
| Idle, wallpaper glass | 151 MB | 153 MB | 213 MB | 215 MB |
| Live Glass, dock and Control Centre or launcher over windows | 203 MB | 204 MB | 272 MB | 273 MB |
| Capture-Compatible, the same | | 191 MB + helper 17 MB | | 253 MB + helper 48 MB |
| After 100 panel openings, wallpaper glass | 184 MB | 185 MB | 248 MB | 247 MB |
| After 100 panel openings, Live Glass | 200 MB | 200 MB | 269 MB | 268 MB |

The target was about 215 MB at idle. Everything that is new in version 2.5 costs 2 MB at idle. That is the
work of one rule: services start when their page opens, or sleep on an event of Windows.

## Graphics memory

| State | 2.0 | 2.5 |
|---|---|---|
| Idle | 144 MB | 144 MB |
| Live Glass with panels | 178 MB | 179 MB |
| Capture-Compatible with panels | | 160 MB + helper 149 MB |

The helper holds two full pictures of every window behind the glass. It ends 1.5 seconds after the last window has left, and all of its
memory with it. An earlier state of 2.5 did the same work inside the main process and grew by 15 MB with every opening, up to 541 MB. Why, and what was done
about it, stands in [Architecture](ARCHITECTURE.md#why-the-third-source-has-a-process-of-its-own).

## Processor and graphics card

| State | 2.0 | 2.5 |
|---|---|---|
| Idle, wallpaper glass | 0.00 to 0.13 %, GPU 0.0 % | 0.00 %, GPU 0.0 % |
| Live Glass, steady motion behind the dock, 30 pictures a second | 5.1 %, GPU 1.9 % | 2.2 %, GPU 2.0 % |
| Capture-Compatible, the same motion | | 1.6 to 4.1 %, helper included, GPU 1.7 % |
| Drawing one frame, on the processor | 0.9 ms | 0.8 ms |

0.13 % is the smallest value this measurement can tell apart from nothing. The figures for motion differ between runs by up to half, depending on the windows that
are open. An earlier run of 2.0 under the same conditions showed 2.3 %.

## From the screen to the glass

How old a picture is when the glass has it, from the moment Windows showed it.

| Method | Delay | Pixels copied for each picture |
|---|---|---|
| Live Glass | 4 to 10 ms | 50,000 of 3,686,000 |
| Live Glass, half resolution | 5 to 7 ms | a quarter of that in memory |
| Capture-Compatible | 18 to 22 ms | 20,000 to 30,000 |

One refresh of this display takes 5.9 ms. Version 2.0 did not measure this. It copied the whole area behind a surface as soon as anything in it
changed, 291,000 pixels for the dock.

## Time

| | 2.0 | 2.5 |
|---|---|---|
| Start to visible desktop, median of 5 | 665 ms | 578 ms |
| Control Centre, message to first frame, median of 20 | 8.1 ms | 7.9 ms |
| Launcher | 7.3 ms | 7.9 ms |
| Window groups | 8.4 ms | 15 to 20 ms, unseen copy |

Start times differ by some 100 ms between runs, so this is no gain, only no loss.

## Games

### What 2.5 cost a game, and why

Rocket League in borderless full screen at 2560 x 1440 without VSync, about 350 frames a second, with Meniscus 2.5 running as the user runs
it. Frame times come from the present events of Windows (the same events PresentMon reads), recorded passively by an event trace while the
game was played; processor time from the kernel's process events. Nothing was injected into the game.

| Situation | Game: frames a second | 1 % low | 99th percentile frame time | Meniscus |
|---|---|---|---|---|
| Game in front, 11 s | 358.8 | 215 | 3.64 ms | 0.00 % of a core, no window visible, no frames |
| The seconds after leaving the game | 350.9 | 163 | 4.81 ms | Peaks of 44 to 48 % of a core, 15.6 % on average, 45 frames a second |
| Game behind a browser, 7 minutes: while Meniscus worked | 350 | | 4.92 ms (mean 2.86 ms) | Live glass and panels |
| The same 7 minutes: while Meniscus rested | 356 | | 4.33 ms (mean 2.81 ms) | Nothing |

With the game in front, 2.5 already drew nothing. What it still kept running behind the game: an event hook on the game's window
for every move, global window hooks, the Bluetooth watchers, the minute tick with an enumeration of all windows, the keyboard hook when the
Windows key opens the launcher, and global shortcuts such as Alt+Space that took those keys away from the game. And the workaround for
the Radeon driver (see [Architecture](ARCHITECTURE.md#a-driver-that-does-not-rest)) counted the main thread's own work as the driver's,
started without need, and stopped trying after four attempts, after which a driver that really polls could have kept a core busy.

The cost came from the moments around the game rather than from the game itself. 2.6 puts all of the above to sleep while a game is in front,
and the workaround looks only at the other threads.

Graphics memory stays allocated while a game runs: Meniscus held 161 MB, the game 1,343 MB, on a card with 8 GB. Giving it back would
save nothing the game could use here, and would make the desktop flicker and come back more slowly.

An outside factor seen in the same traces: Discord's clip recorder (`discord_clips.exe`) was running next to the game.

### 2.6 against 2.5 and against no Meniscus

Method: the game in front, conditions in turn and repeated, 15 seconds of frames each, recorded from the present events of Windows; at the
same time the 3D load and the dedicated graphics memory of the game and of Meniscus from the `GPU Engine` and `GPU Process Memory`
counters. Conditions: Meniscus closed; 2.5; 2.6 with recognition of games switched off; 2.6 with Gaming Mode. The run starts only after nobody
has used the computer for five minutes and stops at the first input.

**Not measured yet.** At the time of writing the computer was never left alone long enough with the game open. Until these figures exist, this
document makes no claim that 2.6 leaves a game unaffected.

## What keeps memory level

Nothing grows without end. The history of notifications keeps 40 entries, icons and window pictures share one store of 96 places, and text that has not been
drawn for 120 frames is forgotten.

## Repeat it

`--bystander` runs the app without taking focus, shortcuts or the taskbar. `--unseen` does not show its windows either, but then Windows and the graphics
driver treat it differently, so use it for functions, not for CPU figures. `--dump` writes memory use, the work of the main thread and
the state of the glass to the log, and a picture of the surfaces to `dump.png`. The folder in `MENISCUS_DATA` keeps such a copy apart from the one you use.
