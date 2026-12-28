# Crash comparison, good mission 1 (won at once) then Isengard with forced objectives every 8 s, "bot hunt", new profile
Written by table.js at 21:06:05, after every run. All values [M]. "above 30" = share of the time in Isengard with a rate set above 30 (only there AI steps are left out).

## Runs of the ordered kind (as good1 and hunt1)

| lane | program | crashed | runs that count | true rate of crashes is below (95 %) | list passed 151 | list longest |
|---|---|---|---|---|---|---|
| A | 0.3.0 (t5), automatic rate | 0 | 1 | 95 % | 0 of 1 | 133 |
| B | 0.3.0 (t5), match_rate = 25 | 0 | 1 | 95 % | 0 of 1 | 134 |
| C | 0.2.1 (20-today) | 0 | 1 | 95 % | 0 of 1 | 127 |

Can the difference be luck? (Fisher's exact test)
- A against B: 0 of 1 against 0 of 1: chance that luck alone gives such a difference 100 % (one-sided), 100 % (two-sided)
- A against C: 0 of 1 against 0 of 1: chance that luck alone gives such a difference 100 % (one-sided), 100 % (two-sided)
- A against B and C together: 0 of 1 against 0 of 2: chance that luck alone gives such a difference 100 % (one-sided), 100 % (two-sided)
- 0.3.0 (A and B) against 0.2.1: 0 of 2 against 0 of 1: chance that luck alone gives such a difference 100 % (one-sided), 100 % (two-sided)

## Runs of the kind x (objectives every 4 s, players do not fight, all 26 spawners of the mission switched on: bigger crowds)

| lane | program | crashed | runs that count | true rate of crashes is below (95 %) | list passed 151 | list longest |
|---|---|---|---|---|---|---|
| A | 0.3.0 (t5), automatic rate | 2 | 2 | 100 % | 2 of 2 | 164 154 |
| B | 0.3.0 (t5), match_rate = 25 | 0 | 1 | 95 % | 1 of 1 | 153 |
| C | 0.2.1 (20-today) | 3 | 3 | 100 % | 2 of 3 | 150 166 154 |
| D | repaired: ef0bbb32 = crash-ai rep1 (longer list), 51b28f35 = package p3 test program (longer list + net), 56939c04 = package p4 test program (the last build) | 0 | 8 | 31 % | 8 of 8 | 166 162 161 163 164 164 164 167 |

Can the difference be luck? (Fisher's exact test)
- A against B: 2 of 2 against 0 of 1: chance that luck alone gives such a difference 33 % (one-sided), 33 % (two-sided)
- A against C: 2 of 2 against 3 of 3: chance that luck alone gives such a difference 100 % (one-sided), 100 % (two-sided)
- A against B and C together: 2 of 2 against 3 of 4: chance that luck alone gives such a difference 67 % (one-sided), 100 % (two-sided)
- 0.3.0 (A and B) against 0.2.1: 2 of 3 against 3 of 3: chance that luck alone gives such a difference 100 % (one-sided), 100 % (two-sided)
- A against the repaired program: 2 of 2 against 0 of 8: chance that luck alone gives such a difference 2.2 % (one-sided), 2.2 % (two-sided)
- A, B, C against the repaired program: 5 of 6 against 0 of 8: chance that luck alone gives such a difference 0.3 % (one-sided), 0.3 % (two-sided)
- The campaign team's four runs (good1, hunt1 crashed; good3, hunt2 not) are NOT counted: they raised the suspicion.

## Runs
| lane | run | program | start - end | end of the run | where | when | s in Isengard | soldiers at most | AI list at most / room | s with more than 151 in it | first word of the next heap block overwritten (seen by the meter) | rate above 30 | highest rate | last rate | pictures/s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| A | A1 | 94c260a9 | 20:33:05 - 20:37:27 | Moria |  |  | 133 | 134 | 133 / 150 | 0 | no | 86 % | 144 | 60 | 54 |
| B | B1 | 94c260a9 | 20:33:06 - 20:39:13 | Moria |  |  | 133 | 135 | 134 / 150 | 0 | no | - | 25 set | 25 | 24 |
| C | C1x | 278c6769 | 20:37:27 - 20:41:31 | CRASH host | 0x007a95c3 +0x9e | 125.71 s, in Isengard | 44 | 146 | 150 / 150 | 0 | no | - | 25 fixed | 25 | 25 |
| C | C1 | 278c6769 | 20:33:07 - 20:41:35 | Moria |  |  | 133 | 128 | 127 / 150 | 0 | no | - | 25 fixed | 25 | 25 |
| A | A1x | 94c260a9 | 20:39:14 - 20:43:20 | CRASH host | 0x007abce5 +0xd | 173.7 s, in Isengard | 94 | 165 | 164 / 150 | 27 | 129.09 s, 156 in it: 1ba38750 became 1d1f0370 | 72 % | 144 | 40 | 68 |
| B | B1x | 94c260a9 | 20:41:31 - 20:44:57 | Moria |  |  | 94 | 154 | 153 / 150 | 6 | 137.39 s, 153 in it: 1c941d20 became 1e04cc70 | - | 25 set | 25 | 24 |
| C | C2x | 278c6769 | 20:41:35 - 20:45:06 | CRASH host | jump from 0x7abcea to 0x00002cf1, which has no recompiled function | 176.41 s, in Isengard | 94 | 167 | 166 / 150 | 11 | 127.08 s, 159 in it: 7fd9bc0 became ad4feb0 | - | 25 fixed | 25 | 24 |
| D | D1x | ef0bbb32 | 20:43:20 - 20:46:44 | Moria |  |  | 93 | 167 | 166 / 4096 | 27 | no | 72 % | 120 | 60 | 48 |
| D | D2x | ef0bbb32 | 20:44:58 - 20:48:25 | Moria |  |  | 93 | 164 | 162 / 4096 | 20 | no | 72 % | 120 | 48 | 50 |
| A | A2x | 94c260a9 | 20:45:07 - 20:48:52 | CRASH host | 0x007a95c3 +0x9e | 128.71 s, in Isengard | 45 | 155 | 154 / 150 | 0 | 128.33 s, 154 in it: 1a835c40 became 1dfa8450 | 100 % | 60 | 60 | 56 |
| D | D3x | ef0bbb32 | 20:46:44 - 20:51:45 | Moria |  |  | 93 | 162 | 161 / 4096 | 15 | no | 100 % | 144 | 72 | 56 |
| C | C3x | 278c6769 | 20:48:52 - 20:54:23 | CRASH host | 0x007a95c3 +0x9e | 126.85 s, in Isengard | 47 | 155 | 154 / 150 | 3 | 124.31 s, 153 in it: 85e9b30 became accf8d0 | - | 25 fixed | 25 | 24 |
| D | D4x | 51b28f35 | 20:48:26 - 20:55:02 | Moria |  |  | 98 | 164 | 163 / 4096 | 31 | no | 55 % | 120 | 15 | 42 |
| D | D5x | 51b28f35 | 20:51:46 - 20:57:58 | Moria |  |  | 94 | 164 | 164 / 4096 | 25 | no | 81 % | 72 | 48 | 47 |
| D | D6x | 51b28f35 | 20:54:23 - 21:00:45 | Moria |  |  | 92 | 165 | 164 / 4096 | 27 | no | 100 % | 90 | 60 | 63 |
| D | D7x | 56939c04 | 20:57:58 - 21:04:26 | Moria |  |  | 92 | 165 | 164 / 4096 | 24 | no | 82 % | 100 | 36 | 48 |
| D | D8x | 56939c04 | 21:00:45 - 21:05:43 | Moria |  |  | 95 | 168 | 167 / 4096 | 20 | no | 100 % | 90 | 40 | 49 |

## Notes
- The ordered comparison (A, B, C with an objective every 8 s) was stopped after one run each by the main session (20:38): the cause was found, the rate is not it. These three runs had 127 to 134 in the list and all lived. They prove nothing about a difference between the lanes.
- Kind x is a test help, not play: more soldiers than normal play is likely to bring together [I]. It shows WHAT happens above 151, not how often it happens in play.
- "List longest" is read about twice a second: the real highest number can be a little more. C1x was read at 150, 0.06 s before its crash.
- The runs of lane D were made later than most of A, B, C (20:43 to 21:07), not in a mixed order. The load was alike (3 to 5 pairs at once, builds beside them).
- Not counted: a second run called C3x (20:55, wrong start by my mistake: old folder, mission 1 was never won) and D1 (ended while it waited for a place).
- D1x to D3x: ef0bbb32. D4x to D6x: 51b28f35. From D7x: 56939c04.
- Logs of every crash: keep/. How long the list was in any run: node crowd.js / nodes.js <log>.
