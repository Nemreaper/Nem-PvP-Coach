# Findings after rule 2

The review classified 31 findings as 27 true, three misleading and one wrong. Rule 2 shows 28 findings. It retains 26 true findings, corrects two and removes three. The remaining true count of four Cheap Shots is still in the cooldown table. Six inferences have Medium confidence and 22 recorded facts have High confidence.

Reimporting all nine logs into a copy of the old database kept 16 rule 1 rows and created 16 rule 2 rows. The new report matched a fresh import and a database reload, including all 16 results and the 3–6 and 4–3 records.

| Match and local start | Arena | Findings in ranked order | Change from review |
|---|---|---|---|
| M01 · 12/3/2026 17:30:12 | Nagrand Arena | 1:40 (Medium) You used Counter Shot on Destruction Warlock. The kick was late by 63 ms after Chaos Bolt completed. The target gained Precognition.<br>3:30 (High) No Scatter Shot cast was logged in 201 s of combat.<br>1:06 (High) 4 of 5 kicks interrupted a cast. | The facts stand. |
| M02 · 12/4/2026 16:56:22 | The Tiger's Peak | 0:37 (High) Binding Shot ended at Medallion use. | The facts stand. |
| M03 · 12/5/2026 04:54:24 | Nokhudon Proving Grounds | 1:11 (Medium) You used Kick on Devourer Demon Hunter. Collapsing Star started 263 ms before the kick. No interrupt was logged.<br>0:54 (High) 1 of 4 kicks interrupted a cast.<br>0:25 (High) Psychic Scream ended at Medallion use. | R1 replaces the late Devour claim. |
| M04 · 12/5/2026 05:41:58 | Nagrand Arena | 1:26 (High) No Scatter Shot cast was logged in 73 s of combat.<br>0:59 (High) 1 of 1 kicks interrupted a cast.<br>1:26 (High) Ice Nova ended at Medallion use. | The facts stand. |
| M05 · 12/5/2026 06:51:33 | Empyrean Domain | 2:27 (Medium) Marksmanship Hunter · Black Arrow dealt 268751 effective damage in the last five seconds. Absorbed damage and overkill are excluded.<br>0:18 (High) Intimidation ended at Medallion use. | R3 replaces Touch of Death with Black Arrow. |
| M06 · 12/5/2026 07:06:08 | The Robodrome | 2:04 (Medium) You used Kick on Affliction Warlock. The kick was late by 28 ms after Unstable Affliction completed. The target gained Precognition.<br>5:13 (Medium) Subtlety Rogue · Eviscerate dealt 288633 effective damage in the last five seconds. Absorbed damage and overkill are excluded.<br>2:49 (High) 5 of 7 kicks interrupted a cast. | R3 keeps Eviscerate and clarifies effective damage. |
| M07 · 12/5/2026 07:45:23 | The Tiger's Peak | 3:08 (Medium) You used Kick on Discipline Priest. No interrupt logged after Penance began. The target gained Precognition.<br>2:13 (High) Scatter Shot ended at Medallion use. | The facts stand. |
| M08 · 12/6/2026 07:24:57 | Nagrand Arena | 3:53 (High) 1 of 1 kicks interrupted a cast.<br>0:18 (High) Leg Sweep, Psychic Scream ended at Medallion use. | The facts stand. |
| M09 · 12/6/2026 07:59:48 | Black Rook Hold Arena | No finding qualified. | The fallback count moved out of findings. |
| M10 · 12/6/2026 08:32:26 | Hook Point | No finding qualified. | R8 removes the 37-second Gouge prompt. |
| M11 · 12/6/2026 08:53:51 | Hook Point | 1:36 (High) Psychic Scream ended at Medallion use. | The facts stand. |
| M12 · 12/6/2026 09:27:37 | Nagrand Arena | 3:58 (High) 1 of 7 kicks interrupted a cast.<br>0:18 (High) Intimidating Shout ended at Medallion use. | The facts stand. |
| M13 · 12/6/2026 09:59:57 | Maldraxxus Coliseum | 1:01 (High) Gouge ended at Medallion use. | R8 removes the Gouge prompt. |
| M14 · 12/8/2026 12:56:46 | Enigma Crucible | 0:32 (High) 1 of 1 kicks interrupted a cast. | The facts stand. |
| M15 · 12/8/2026 16:11:03 | Enigma Crucible | 1:42 (High) No Chimaeral Sting cast was logged in 91 s of combat.<br>0:37 (High) Blinding Sleet ended at Medallion use. | The facts stand. |
| M16 · 12/9/2026 17:16:09 | Enigma Crucible | 1:25 (High) 3 of 3 kicks interrupted a cast.<br>0:35 (High) Cyclone ended at Medallion use. | The facts stand. |

## Raw evidence and decisions

**R1.** Archive 120526_045323 lines 6503, 6504 and 6563 show Devour completed at 04:55:35.757, Collapsing Star started at 04:55:35.758 and Kick landed at 04:55:36.021. The interval is 263 ms. The review gave 256 ms. The 63 ms Chaos Bolt finding stands because the subsequent Incinerate started and completed in the same millisecond as Chaos Bolt (120326_172911 lines 8599–8602). Its duplicate possible kick is gone.

**R2–R3.** At Empyrean the local death ends the cooldown window 12.501 s before the recorded end. At Robodrome the gap is 11.123 s. Empyrean Touch of Death dealt 734,894 minus 645,679 overkill, leaving 89,215 effective damage. Black Arrow led with 268,751.

**R4–R6.** Unfinished non-Shuffle arenas stay unknown. Missing combatants and unsupported builds generate warnings. Control totals are 25.588 s at Black Rook and 13.471 s at Nokhudon.

**R7.** Archive 120526_065035 lines 72427 and 72618–72626 show Penance at 07:48:31.166, Kick at 07:48:32.293, Precognition at 07:48:32.294 and Penance heals through 07:48:32.317. The tip gives the 1.1 s delay. These events do not establish when the channel ended.

**R8.** The minimum of 60 active seconds removes the short Hook Point prompt while preserving the 73-second Scatter Shot case. Gouge remains in the cooldown table.
