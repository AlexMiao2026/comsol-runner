# COMSOL licence terms and built-in features for a batch controller

Public texts read on 2026-12-22, for COMSOL Multiphysics 6.4. This is a reading, not legal advice. Nothing here comes from an installed licence file. Labels: **[V]** vendor, **[Ind]** independent, **[A]** anecdote, **[Inf]** our inference. **Not confirmed** = not seen on a page we opened.

## Short answer

1. **The type of the licence decides.** Named Single User: the same person may run on two computers at once. CPU-locked: one computer and no remote start. [V]
2. Several sessions on one computer are allowed for both types, according to the Installation Guide. [V]
3. The 6.4 agreement has no clause on batch runs, scripts or AI agents. The v2027 agreement names AI systems as a source of API input. [V]
4. No built-in feature we checked replaces the controller. Cluster features are closed to single-user licences, and COMSOL Server only hosts Applications. [V] The Batch Sweep and External Process pages were not opened, so for those two this is not confirmed.
5. v2027 is released with an official MCP server. Its release page mentions no queue and no batch jobs. [V]

## Licence

Agreement read: COMSOL Software License Agreement, version "COMSOL 6.4", part number CM010005, PDF created 2025-10-05. URL: https://cdn.comsol.com/doc/6.4.0.293/COMSOL_SoftwareLicenseAgreement.pdf (all versions: https://www.comsol.com/sla/)

| | Named Single User, 2(h)(i) | CPU-locked, 2(h)(ii) | Floating Network, 2(h)(iii) |
|---|---|---|---|
| Computers | Up to 4, for the Named User only; at most 2 transfers a year | 1 designated physical computer; changed at most twice a year | Central server, plus individual installs controlled by the licence manager |
| Same person on two computers at once | Yes, on 2 of the 4 | No | Limited by the number of concurrent users bought; how one person on two computers is counted is not confirmed |
| Sessions on one computer (guide) | No limit | No limit, one user at a time | No limit for one concurrent user running locally |
| Remote start | Only "via a single encrypted connection providing secure remote access". VPN and RDP are the examples; SSH is not named | Not allowed; the user must be at the computer | Allowed |
| Client-server mode | Clause bans it; the manual allows it on one computer | Clause silent; the manual allows it on one computer | Allowed, also on separate computers |
| Cluster or cloud | Not allowed | Not allowed | Allowed |

All cells are [V]. "Guide" is the 6.4 Installation Guide page License Types; the agreement itself sets no session limit. COMSOL's licensing page agrees with the guide and says the agreement takes precedence.

**Two COMSOL texts disagree on client-server mode.** The 6.4 Reference Manual says client and server may run on the same computer with all three licence types, and need a floating licence on separate computers. [V] The ban in 2(h)(i) makes no exception for one computer. We read it as meant for separate computers. [Inf, not confirmed]

### Clauses for every type

- 2(h)(vi): multicore computers are allowed, so the licence does not limit cores per job. [V]
- 2(h)(viii) with 1(ag): use only inside the country of delivery or the wider region on the invoice, unless COMSOL agrees in writing. This matters for a laptop that travels. [V]
- 2(j): no automated check-out or check-in of licence seats to get around licence management. [V] A queue that starts jobs is not that; code that waits for or juggles seats could be. [Inf]
- 2(h)(xi): COMSOL may not be used to develop a separate program that copies, competes with or replaces COMSOL functions. [V] A private launcher that starts COMSOL for every job does not look like that, but ask before publishing it. [Inf, not confirmed]
- AI agents and scripts: 6.4 names neither. A Named Single User licence must be operated by the Named User only; whether an agent working under that person's account counts as that person is not stated. [V for the clause, reading not confirmed]
- v2027 adds AI systems to definitions 1(d), 1(h) and 1(x). We compared both texts: 2(h)(i) to (iii) and 2(j) did not change. New terms apply only once the new release is installed (18 and 7(b)), so 6.4 stays under the 6.4 agreement. [V]

### What the academic addendum adds

It applies only if a degree-granting institution bought the licence at academic prices, 2(h)(v). If the two texts conflict, the addendum wins (Section 2). [V]

- Use is tied to campus computing facilities, for teaching and research there. Commercial, government and contract work is banned (preamble). [V]
- A student may use the licence off campus, for a thesis or diploma only (Section 2). [V]
- Named Single User: remote use is allowed for academic purposes, with the same limits as 2(h)(i) (Section 5). [V] CPU-locked: no such right is given, so the ban in 2(h)(ii) stands. [Inf]
- Floating Network and Class Kit: campus network only, or an encrypted connection such as VPN or RDP (Section 5). [V]
- Class Kit: teaching only, no research and no cluster computing (Section 3). [V]

### Finding the type

The guide's sample licence file starts with a comment that shows a type code beside the licence number (FNL in the sample). [V] The same layout for the single-user types is not confirmed, and neither are Help > About and the COMSOL Access website as places that show it. Look it up by hand.

### Rules for the runner [Inf]

1. Never run on more than two computers at once, counting the COMSOL window, unless the licence clearly allows more.
2. Let a program on each computer start COMSOL locally. With a CPU-locked licence each computer needs its own one, and the person must be there.
3. Keep the controller reachable for the owner only. COMSOL says the Named Single User licence is not meant for shared computers or servers. [V]
4. Prefer batch runs. If `comsol mphserver` is used, keep client and server on the same computer. No cluster nodes, no waiting for licence seats.

## Built-in features

"nc" = not confirmed, because no page on that point was opened.

| Feature | Queue, priority | Windows + macOS | Cores per job | Cancel | Live percent | Licence | Verdict |
|---|---|---|---|---|---|---|---|
| Batch command | None seen | One computer per call | `-np` | `-stop`, `-cancel`, `.status` file | Log lines | No special one named | **Building block** [V] |
| Batch Sweep | nc | nc | nc | nc | nc | nc | Runs the parameters of one model, so no replacement [Inf] |
| Cluster Sweep, Cluster Computing | Handed to a scheduler (HPC Pack or General) | macOS on Apple silicon only | `-nn` with `-np` | `.status` file | Progress and Log windows | Floating only | **Not usable** with a single-user licence [V] |
| External Process | nc | nc | nc | nc | Progress window | nc | Not judged |
| COMSOL Server | nc | nc | nc | nc | nc | Own server licence | **Not useful**: hosts Applications only, 2(h)(iv) [V] |
| Model Manager | nc | nc | nc | nc | nc | nc | Storage for batch input and logs [V]; not a queue [Inf] |

## Batch semantics that change the design

| Option | 6.4 documentation [V] | Effect on the design |
|---|---|---|
| `-stop <level>` | Progress level at which to stop. A higher level stops sooner; default 100 | Always send 100. Agrees with our test |
| `.status` file | One line: `Cancel`, `Stop` or `Stop <level>` | Tested afterwards: the documented single line works, so the engine uses it |
| `-operation` | `progress`, `cancel`, `stop`, `update`, `clear` or `rerun` on a batch job | Not tested. May be a documented way to read progress |
| `-pname`, `-plist`, `-checklicense` | MPH files only (`-paramfile`: not stated). Parameter values are set first, then the sweep runs | No use for class jobs. **Disagrees** with our note of a duplicate-name error when the model already sweeps the parameter |
| `-prodargs` | Adds arguments at the end of the call. `main` is not mentioned | Passing arguments to `main` works in our test but is undocumented. Test it behind `-prodargs` |
| `-recover`, `-continue`, `-autosave` | Recovery is on by default. `-recover` finds the recovery folder through a file in the working directory, else restarts the input file | One working directory per job, kept after a crash. Use with class files: not confirmed |
| `-prefsdir`, `-configuration`, `-data`, `-recoverydir` | The last three default to folders below the preferences; `-data` is cleared at start. The macOS page says `-prefsdir` does not move the configuration folder | Set all four per job; COMSOL suggests `@process.id` in the path |
| `-np` | Default is all cores. On macOS it goes before `batch` | Always set it when jobs overlap |
| `-batchlog`, `-batchlogout`, `-alivetime` | Log file; copy of the log to standard output; seconds between status writes | Use all three for the live view |
| `-punit`, `-methodinputnames`, `-methodinputvalues` | Not on the Windows or macOS page | Do not rely on them |
| Progress lines | An estimate of how far the run is | **Disagrees**: we measured a restart at 0 for each operation. Count our own steps |
| Exit code | Not mentioned | Keep judging a run by its log and output file |

## Next release

- Released: the agreement page lists v2027 (build 2027.0.0.305) and v2027 Update 1 (2027.0.0.310). [V] The release day is not confirmed.
- The MCP server lets AI agents build, solve and check models through the COMSOL API. The release page gives no tool list, licence, operating system, batch or queue function. [V] It works with a COMSOL Multiphysics server [V], so keep both on one computer. [Inf]
- macOS gets the Application Builder, Java Shell and Chatbot. [V] Java version and batch options: not confirmed.

## Community projects

Not searched.

## Not found or not confirmed

- Any COMSOL statement on SSH, unattended runs or AI agents under 6.4.
- Java calls that report progress, and a documented way to solve one frequency or parameter at a time. Details of Batch Sweep, External Process, COMSOL Server queues and Model Manager.

## Sources (all read 2026-12-22)

- COMSOL Software License Agreement, 6.4, 2025-10-05, URL above; and v2027 Update 1, 2026-11-16: https://cdn.comsol.com/doc/2027.0.0.310/COMSOL_SoftwareLicenseAgreement.pdf
- COMSOL License Options, undated: https://www.comsol.com/products/licensing
- License Types, and The License File and The License Features, 6.4: https://doc.comsol.com/6.4/doc/com.comsol.help.comsol/comsol_installation.02.006.html and https://doc.comsol.com/6.4/doc/com.comsol.help.comsol/comsol_installation.02.030.html
- COMSOL Commands on Windows and on macOS, 6.4: https://doc.comsol.com/6.4/doc/com.comsol.help.comsol/comsol_ref_running.38.31.html and https://doc.comsol.com/6.4/doc/com.comsol.help.comsol/comsol_ref_running.38.33.html
- Reference Manual 6.4, batch and cluster pages: https://doc.comsol.com/6.4/doc/com.comsol.help.comsol/comsol_ref_running.38.08.html and https://doc.comsol.com/6.4/doc/com.comsol.help.comsol/comsol_ref_running.38.28.html
- Running COMSOL Multiphysics in Client-Server Mode, 6.4: https://doc.comsol.com/6.4/doc/com.comsol.help.comsol/comsol_ref_running.38.14.html
- How to Install a Named Single-User License, undated: https://www.comsol.com/support/learning-center/article/how-to-install-a-named-single-user-license-nsl-126562
- COMSOL Desktop Updates, v2027: https://www.comsol.com/release/v2027/comsol-desktop
- Using COMSOL Multiphysics in Client-Server Mode, v2027: https://www.comsol.com/support/learning-center/article/using-comsol-multiphysics-in-clientserver-mode-168252
