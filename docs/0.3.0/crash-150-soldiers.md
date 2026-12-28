# REPAIR, part "ai" (27 Dec, written 20:50)

[M] = measured, [R] = read in the code, [I] = inferred.

## Answer
The suspicion is WRONG: rate.rs is not the cause of the two crashes. The cause is a fault of the game of 2009 that version 0.2.1 has too. It is found and repaired, and the package already has the repair (git 9c0903f).
**Setting the automatic rate to 25 would not help: 0.2.1, which always runs 25 steps, crashed in 2 of 2 runs with big crowds [M, crash-compare C1x, C2x].**

## Cause
- [R] The computer's AI keeps one list of ALL living soldiers ([e56c5c]: address, count, room). 007aa34d makes it with room for 150 (600 bytes). 007a9e10 adds a soldier without looking at the room. The lists per side (007a9df9) do look.
- [R] The block of 600 bytes really holds 151 entries. Soldier 153 is written onto the first word of whatever lies behind it, 154 onto the second, and so on.
- [M, crash-again i1] An allocator watch in a running game: this block was written over its end, by two entries. It was the only block of the whole session. No freed block and no model was written to before.

## The two crashes
| | proof |
|---|---|
| Crash 2 (007a957c) | [R] The object read as "players' list" is made right after the soldiers' list; its first FIVE words were foreign pointers, the sixth intact = 157 soldiers. [M] The state after the crash says 53 + 104 = 157 alive. |
| Crash 1 (model given back at the end of the level) | [M] Exactly the FIRST word of a live model was the address of a game object = 153 soldiers; the run had 148 to 155 alive for about 45 s. [M, crash-cause hitold] The same damage put in on purpose gives the same fault address. That this list wrote it in that run: [I]. |

## Why not rate.rs
- [M] Crash 2 came at 25 steps/s. There rate.rs calls the original AI step every time.
- [R] Dead soldiers do not wait for the AI step 007a2925. They leave the lists at once, by an event (007aa6e5: 0 = add, 1 and 2 = remove; players 007a9d02: 3 and 4). The queue of requests is served in every step, outside of 007a2925 (00944b6b).
- [R] Beside deciding, the AI step counts steps, clears counters, works out path costs and asks for ONE soldier to be taken away if a side has too many (007aa27a). Its work lists go round by real-time budgets (7 ms in all), so entries waited several steps in 2009 too.

## Repair
Five patches in mods/Conquest.txt, no new code: room 4096 instead of 150 for the soldiers' list, and the same for the two other lists made in the same function that are added to without a look (50 -> 4096, 50 -> 2048).
- Diff: `crash-ai.diff` (against together/game/deliver/crates, patch -p1; laid on a fresh copy = identical [M]). `apply.js` beside it lays the same onto any state of the crates.
- The package's five patch lines are the same as mine. Only two comments there are inexact (the second list holds other things than soldiers; the queue is served in the next step). No rebuild needed for that.
- Test program: `rep1.exe` (ef0bbb329e32aee1; state of deliver/crates + this repair, without the net of crash-cause).
- Gameplay [R]: no number the game decides by is changed; up to 150 soldiers it does the same as before. Above that the original damaged its memory.

## Runs with big crowds (made by crash-compare with two copies; numbers taken by me from their logs) [M]
| program | runs | list at most | end |
|---|---|---|---|
| 0.2.1 (25 steps) | C1x, C2x | 150 (last reading 0.06 s before), 166 | both CRASHED |
| 0.3.0, automatic rate | A1x, A2x | 164, 154 | both CRASHED |
| 0.3.0, rate 25 | B1x | 153 | lived, memory behind the list was overwritten |
| 0.3.0 + this repair, automatic rate | D1x, D2x | 166, 162 of 4096 | both on to Moria, 0 FATAL, nothing overwritten |

Two good runs are few. With the reading of the code and the allocator watch I hold the cause for proven; crash-compare goes on with D runs (from D5x on with the package's own test program).

## Not proven, open
1. [R] A SECOND place with a fixed room, not repaired: the squad organiser (one per side) has 100 list nodes for ordinary soldiers and 40 for a second kind, and 008d558b / 008d577d take one without looking. With more than 100 fitting computer soldiers on ONE side it would read address 0. The game itself holds a side near its limit: side 2 stood at 103 to 106 in many runs, and none of the logs I searched has a fault in 008dxxxx [M]. How many nodes were in use was not measured. If a log ever says "nearest recompiled function 0x008d558b" or "0x008d577d": `patch 008d59c0 6A 64 -> 6A 7F` and `patch 008d59ca 6A 28 -> 6A 7F` give 127 each. Written down only, NOT built or tested, not in the diff.
2. [R] The work lists of the AI have room for 320 and are not checked either. Highest crowd seen: 168.
3. "Every such list" is not finished: my search found 146 places that add without an obvious check. I read only some of the AI ones; no further overflow is proven.
4. More than 150 alive needs forced objectives (every 3 to 8 s). Normal playing hardly gets there [I].

## Later
Point 1 was repaired after 0.3.1, with room for 1024 instead of 127 (`Conquest.txt`, patches 00447165 and 008d59ea). Point 2 needs nothing: each of these lists has one entry for each living soldier (one of them up to 19 more, and room for 370), and a side gets no new soldiers from its places once 100 live.
