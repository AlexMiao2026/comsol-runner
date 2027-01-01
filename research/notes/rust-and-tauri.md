# Rust engine, Tauri 2 app and SSH bridge: technical basis

Checked on 2026-12-22. Labels: **[T]** tested on this Windows 11 PC, **[D]** documented (link), **[N]** not verified (not confirmed).
Not tested: anything on the Mac, a real SSH connection, and COMSOL as the started program. The tests were small throwaway programs (Rust standard library, Python); the crates were read about, not built.

```text
Task Scheduler / launchd --starts--> engine --starts--> COMSOL (one job object or process group per run)
                                       |
                    named pipe / Unix socket, JSON lines, current user only
                                       |
        +------------------------------+-----------------------------+
  comsolq (CLI)          app: page <-Channel- Rust          comsolq bridge <-- ssh stdin/stdout -- other computer
```

**Changed after this note was written:** the computer with the queue opens the SSH connection to every other
one, not the Mac to Windows. And the app is one window with [five pages](../../plan/design.md#pages), without an icon beside the clock and
without notices. What stands below about these two is not used. The last table shows what else was
[built differently](#built-differently).

## 1. Local connection

- **Crate:** `interprocess` 2.4.11 (feature `tokio`) has one interface for named pipes and Unix sockets and takes the Windows access list without unsafe code [D] ([listener](https://docs.rs/interprocess/2.4.11/x86_64-pc-windows-msvc/interprocess/os/windows/local_socket/trait.ListenerOptionsExt.html)). tokio 1.55.0 alone works too, but needs unsafe code for that list [D] ([ServerOptions](https://docs.rs/tokio/1.55.0/tokio/net/windows/named_pipe/struct.ServerOptions.html)).
- **Windows, current user only:** by default everyone on the PC may read from a pipe [D] ([pipe security](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights)). With the list `D:P(A;;GA;;;<user SID>)` a client of the same user was served: first answer 30 ms, then 0 to 2 ms [T].
- **Name taken by another program:** a second server on the same name was refused (error 5) with the first-instance flag [T]. `interprocess` has this flag and the one that refuses other computers [D] ([source](https://github.com/kotauskas/interprocess/blob/2.4.11/src/os/windows/named_pipe/listener/create_instance.rs)).
- **Pipe opened from an SSH session of the same user:** [N]. It should work: Windows OpenSSH logs a key login on as the same user, with logon type Network [D] ([source](https://github.com/PowerShell/openssh-portable/blob/latestw_all/contrib/win32/win32compat/win32_usertoken_utils.c)). It would fail if the list named the logon session (a suggestion on Microsoft's page) or denied the group NETWORK.
- **macOS, current user only:** connecting needs search access to the folder and write access to the socket [D] ([connect](https://keith.github.io/xcode-man-pages/connect.2.html)), so a folder with mode 0700 is the lock. `interprocess` cannot set the socket's own mode there, it returns "Unsupported" [D] ([mode](https://docs.rs/interprocess/2.4.11/interprocess/os/unix/local_socket/trait.ListenerOptionsExt.html)). Path: at most 104 characters [D] ([unix](https://keith.github.io/xcode-man-pages/unix.4.html)).
- **Trap:** on a pipe opened as an ordinary file (`std::fs::File`) a write waits until a waiting read has ended [T]. Bridge and CLI must open it through `interprocess` or tokio.

## 2. Bridge over one SSH connection

- **Real connection:** [N]. Locally, a Rust program behind `powershell.exe -c`, on the kind of pipes the SSH server creates [D] ([source](https://github.com/PowerShell/openssh-portable/blob/latestw_all/contrib/win32/win32compat/fileio.c)), returned JSON, Chinese text, a 200 KB line and raw bytes unchanged. First answer 321 ms, later 0 to 4 ms; it ended 28 ms after its input closed [T].
- **Shell:** the server hands the command to the default shell with `-c` [D] ([source](https://github.com/PowerShell/openssh-portable/blob/latestw_all/contrib/win32/win32compat/w32-doexec.c)); here that is Windows PowerShell 5.1 [T]. Use the full path of `comsolq.exe`, without spaces or quotes: a quoted path failed unless `&` stood before it [T].
- **Programs started in the session end with it,** because the server uses a job object that closes them [D] (same source). An earlier log of the owner shows this for a COMSOL server. The bridge must never start the engine itself.
- **Dead links** go unnoticed by default. `ServerAliveInterval 15` ends them after about 45 s, `BatchMode yes` fails instead of asking [D] ([ssh_config](https://man.openbsd.org/ssh_config)). `-T` keeps a terminal out of the byte stream [D] ([ssh](https://man.openbsd.org/ssh)).

## 3. COMSOL outlives the engine and is found again

- **Windows:** Rust leaves a child running when its handle is dropped [D] ([Child](https://doc.rust-lang.org/stable/std/process/struct.Child.html)). A Rust starter ended at once; its child ran on, kept writing to its file and was found again by process id with the identical creation time [T]. Flags: `CREATE_NO_WINDOW`, `CREATE_NEW_PROCESS_GROUP`. With `DETACHED_PROCESS`, programs started by the child opened visible windows in another project's measurement [D] ([record](https://github.com/maccavelli/go-selfupdate-lib/blob/v1.19.0/docs/decisions/0021-MADR-task-scheduler-lifecycle-and-windowless-children.md)).
- **Trap, inherited handles:** whoever read the starter's output had to wait for the child (5.1 s instead of 0.0 s), although the child had its own output file. Without the inherit flag on the starter's standard handles it was 0.0 s [T]. Rust passes on every inheritable handle [D] ([CommandExt](https://doc.rust-lang.org/stable/std/os/windows/process/trait.CommandExt.html)).
- **Engine started by Task Scheduler:** in that same record, ending the task left the children alive, and leaving the task's job was refused [D]. One report says the opposite for a task with highest rights [D] ([issue](https://github.com/GHSaiMo/antigravity-mobile/issues/56)). Here [N]. Do not use `CREATE_BREAKAWAY_FROM_JOB`.
- **Identity:** process id plus creation time from `GetProcessTimes` [D] ([page](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes)) or, on macOS, seconds and microseconds from `proc_pidinfo` [D] ([header](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/proc_info.h)). `sysinfo` has whole seconds only [D] ([Process](https://docs.rs/sysinfo/0.40.5/sysinfo/struct.Process.html)). Windows does not reuse an id while a handle to the process is open [D] ([article](https://devblogs.microsoft.com/oldnewthing/20110107-00/?p=11803)).
- **End the tree, Windows:** one named job object per run, without kill-on-close. `TerminateJobObject` ended a small tree in 4 ms; the job could be opened again by name only if the child had inherited its handle [T]. The job also adds up processor time, ended processes included [D] ([accounting](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_accounting_information)). `PROC_THREAD_ATTRIBUTE_JOB_LIST` puts COMSOL in it from the start [D] ([attributes](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)). With COMSOL [N]. Second way: `taskkill /T /F`; it returned 5 to 7 ms before the process was gone, so wait for the end [T].
- **macOS:** `process_group(0)` gives COMSOL its own group [D] ([CommandExt](https://doc.rust-lang.org/stable/std/os/unix/process/trait.CommandExt.html)); launchd ends only what is left in the engine's group [D] ([launchd.plist](https://keith.github.io/xcode-man-pages/launchd.plist.5.html)); a signal to the negative group number reaches the whole group [D] ([kill](https://keith.github.io/xcode-man-pages/kill.2.html)). Whether COMSOL's own children stay in that group: [N].

## 4. Measuring

- **Processor and memory:** `sysinfo` 0.40.5 on both systems. Processor use needs two readings, can exceed 100 % per process, and there is no sum over a process tree [D] ([Process](https://docs.rs/sysinfo/0.40.5/sysinfo/struct.Process.html)): add up by parent id, or read the job object on Windows.
- **macOS memory:** `available_memory()` includes memory in active use, so take total minus used [D] ([source](https://github.com/GuillaumeGomez/sysinfo/blob/v0.40.5/src/unix/apple/system.rs)).
- **Disk:** free space per drive [D] ([Disk](https://docs.rs/sysinfo/0.40.5/sysinfo/struct.Disk.html)); per process, Windows reports all input and output, not only the disk [D] ([Process](https://docs.rs/sysinfo/0.40.5/sysinfo/struct.Process.html)).
- **GPU, Windows:** `nvml-wrapper` 0.13.0 [D] ([Device](https://docs.rs/nvml-wrapper/0.13.0/nvml_wrapper/device/struct.Device.html)). NVIDIA's library, called directly here, gave total memory (24,564 MiB), used memory and use in percent in 0.9 ms [T].
- **GPU memory per process is unavailable under WDDM:** confirmed by NVIDIA [D] ([NVML](https://docs.nvidia.com/deploy/nvml-api/api/structnvmlProcessInfo__t.html)) and here for 33 of 33 processes [T]. One job at a time holds the GPU, so take the rise of the whole card.
- **GPU, Mac:** `sysinfo` reports use in percent, no memory [D] ([Gpu](https://docs.rs/sysinfo/0.40.5/sysinfo/struct.Gpu.html)); on the Mac [N].

## 5. Database

- `rusqlite` 0.44.0 with `bundled` builds in SQLite 3.55.0 [D] ([README](https://github.com/rusqlite/rusqlite/blob/v0.44.0/README.md)). That is newer than 3.51.3, which fixed a rare corruption in WAL mode. WAL allows one writer at a time [D] ([WAL](https://www.sqlite.org/wal.html)), so one engine thread owns the writing connection.
- `sqlx` 0.9.1 adds a background thread per connection [D] ([connection](https://docs.rs/sqlx/0.9.1/sqlx/struct.SqliteConnection.html)), and its checked queries need a database or saved query data at build time [D] ([README](https://github.com/launchbadge/sqlx/blob/v0.9.1/README.md)). No gain for a single writer.

## 6. Tauri 2 app

- **Pattern:** none of the 159 English pages describes or warns against an independent background program [D] ([docs source](https://github.com/tauri-apps/tauri-docs/tree/v2/src/content/docs)). A sidecar does not fit: the shell plugin ends its child processes when the app exits [D] ([plugin](https://docs.rs/tauri-plugin-shell/2.6.0/tauri_plugin_shell/fn.init.html)).
- **Page and Rust:** `subscribe` becomes a command that receives a `Channel`, `send` a plain command [D] ([guide](https://v2.tauri.app/develop/calling-frontend/)). Not events: in an open Windows fault their contents stay in the page's memory [D] ([issue](https://github.com/tauri-apps/tauri/issues/12724)). The panel's sample state is 39,580 bytes for 25 jobs [T], so send all of it each time, and again when the window is shown. Memory growth over days: [N].
- **Smallest setup, static files, no Node:**
```text
app/Cargo.toml                 tauri 2.13.1 (feature "tray-icon"), tauri-build 2.8.1, tauri-plugin-single-instance 2.5.5,
                               tauri-plugin-notification 2.8.1, tauri-plugin-autostart 2.7.0
app/build.rs                   tauri_build::build()
app/tauri.conf.json            build.frontendDist "../ui", app.withGlobalTauri true, windows[0].minWidth / minHeight, bundle.active false
app/capabilities/default.json  permissions ["core:default"]
app/icons/icon.ico             needed by the Windows build
```

- The `frontendDist` folder is built into the program and needs no dev server; `withGlobalTauri` gives the page `window.__TAURI__`; the minimum size is in logical pixels; `bundle.active` false makes only the executable [D] ([config](https://schema.tauri.app/config/2)). Icon: [D] ([tauri-build](https://docs.rs/tauri-build/2.8.1/tauri_build/struct.WindowsAttributes.html)).
- **Build:** `cargo install tauri-cli`, then `cargo tauri build` [D] ([project](https://v2.tauri.app/start/create-project/)). Plain `cargo build` lacks the production switch that this tool sets [D] ([features](https://docs.rs/tauri/2.13.1/tauri/index.html)). Needed: Microsoft C++ Build Tools and WebView2, or Apple's Command Line Tools; build each app on its own system [D] ([prerequisites](https://v2.tauri.app/start/prerequisites/)).
- **Tray:** `TrayIconBuilder` in Rust [D] ([tray](https://v2.tauri.app/learn/system-tray/)). **Single instance:** register that plugin first [D] ([plugin](https://v2.tauri.app/plugin/single-instance/)). **Autostart of the app** (the engine does not need it): `tauri-plugin-autostart` 2.7.0, a LaunchAgent on macOS [D] ([plugin](https://v2.tauri.app/plugin/autostart/)); its method on Windows [N].
- **Icon and menu while it runs:** icon, tooltip and menu can be changed, text beside the icon not on Windows [D] ([TrayIcon](https://docs.rs/tauri/latest/tauri/tray/struct.TrayIcon.html)). A left click opens the menu by default [D] ([builder](https://docs.rs/tauri/latest/tauri/tray/struct.TrayIconBuilder.html)). An entry gets a new text with `set_text` and turns grey with `set_enabled` [D] ([MenuItem](https://docs.rs/tauri/latest/tauri/menu/struct.MenuItem.html)).
- **Notices:** since 2.6.0 of the plugin a click on a notice or its button reaches the app on the desktop too [D] ([changes](https://raw.githubusercontent.com/tauri-apps/plugins-workspace/v2/plugins/notification/CHANGELOG.md)), although the guide still calls buttons mobile only [D] ([guide](https://v2.tauri.app/plugin/notification/)). The handler must exist before the first notice. On the Mac, two or more buttons go into a menu. On Windows no click is reported once the notice has moved to the notification centre [D] ([builder](https://docs.rs/tauri-plugin-notification/latest/tauri_plugin_notification/struct.NotificationBuilder.html)). A shown one cannot be removed on either system [D] ([Notification](https://docs.rs/tauri-plugin-notification/latest/tauri_plugin_notification/struct.Notification.html)).
- **Notices need an installed app on Windows**, else they bear the name of PowerShell [D] (guide). So `bundle.active` false is not enough: either Tauri's installer or an own entry in the start menu. Which one, and all of this on both systems: [N].
- **Permissions:** the app's own commands are allowed for its windows by default [D] ([capabilities](https://v2.tauri.app/security/capabilities/)); plugin commands called from the page must be listed.
- **Unsigned, Windows:** no signature needed for a program that was not downloaded by a browser. Smart App Control would block it without exceptions [D] ([signing](https://v2.tauri.app/distribute/sign/windows/)); it is off here [T].
- **Unsigned, macOS:** Apple silicon runs only signed programs, but the linker adds a sufficient ad-hoc signature by itself [D] ([Apple](https://developer.apple.com/documentation/macos-release-notes/macos-big-sur-11_0_1-universal-apps-release-notes)). Gatekeeper checks downloaded software [D] ([Apple](https://support.apple.com/guide/security/gatekeeper-and-runtime-protection-sec5599b66df/web)), so build on the Mac from Git. On the Mac [N].

## 7. Start at login without administrator rights

- **Windows task** for this user, only when logged on, lowest rights. Another project registered such a task without elevation [D] ([record](https://github.com/maccavelli/go-selfupdate-lib/blob/v1.19.0/docs/decisions/0032-MADR-task-scheduler-registration-and-one-shot-handoff.md)); here [N], as it would have changed this PC. Name the user in the trigger: empty means any user [D] ([UserId](https://learn.microsoft.com/en-us/windows/win32/taskschd/logontrigger-userid)).
- **Defaults to change:** priority 7 is below normal [D] ([priority](https://learn.microsoft.com/en-us/windows/win32/taskschd/tasksettings-priority)) and children inherit that [D] ([CreateProcess](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw)); an existing task-started program here runs below normal [T]. A task is stopped after 72 hours [D] ([limit](https://learn.microsoft.com/en-us/windows/win32/taskschd/tasksettings-executiontimelimit)); that `PT0S` means "no limit" is [N]. After a crash, a repeating trigger with "ignore new" brought the program back, `RestartOnFailure` did not [D] (record in section 3).
- **Not a service:** it runs in session 0 [D] ([services](https://learn.microsoft.com/en-us/windows/win32/services/interactive-services)), and reports about CUDA there differ [D] ([forum](https://forums.developer.nvidia.com/t/cudagetdevicecount-fails-to-detect-device-in-windows-service/273671)). A task runs as the user, so COMSOL finds its settings in the user's folder. Simple second way: the `Run` registry key, without restart [D] ([Run](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys)).
- **macOS LaunchAgent** in `~/Library/LaunchAgents` [D] ([launchd](https://keith.github.io/xcode-man-pages/launchd.8.html)), loaded with `launchctl bootstrap gui/<uid>`, only after a login at the screen [D] ([launchctl](https://keith.github.io/xcode-man-pages/launchctl.1.html)). `ProcessType` `Interactive` avoids throttling, `KeepAlive` restarts it [D] ([launchd.plist](https://keith.github.io/xcode-man-pages/launchd.plist.5.html)). On the Mac [N].
- **macOS 15 and later:** a LaunchAgent, and the `ssh` it starts, need the user's permission for Wi-Fi and Ethernet addresses. VPN addresses do not count as local [D] ([TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)). So use `ssh win` (Tailscale), not `ssh win-lan`.

## 8. Keeping the machine awake

- `keepawake` 0.6.1 with `.idle(true)` on both systems [D] ([Builder](https://docs.rs/keepawake/0.6.1/keepawake/struct.Builder.html)). On Windows the request belongs to one thread, which must stay alive, and it cannot stop a sleep the user starts [D] ([Windows](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-setthreadexecutionstate)); the same holds on macOS, closed lid included [D] ([IOPMLib](https://github.com/apple-oss-distributions/IOKitUser/blob/main/pwr_mgt.subproj/IOPMLib.h)). Not run here [N].

## Decisions

| Decision | Crate or mechanism, version | Reason | Main risk |
|---|---|---|---|
| Local connection | `interprocess` 2.4.11, tokio 1.55.0 | one code path, access list without unsafe code | access from an SSH session not tested |
| Computer to computer | `ssh -T mac .comsol-runner/bin/comsolq bridge` | no open port; bytes unchanged in the local test | not run over real SSH |
| COMSOL processes | Windows job object (`windows-sys` 0.61.2), `process_group(0)` on macOS | survives a controlled engine exit under Task Scheduler [T] | LaunchAgent handoff untested |
| Finding a run again | process id + creation time, system call | tested; safe against reused ids | `sysinfo` alone is too coarse |
| Queue | `rusqlite` 0.44.0, `bundled` | one writer, current SQLite | a second writer would have to wait |
| Processor, memory, disk | `sysinfo` 0.40.5 | both systems | no tree sums; macOS "available" misleads |
| GPU | `nvml-wrapper` 0.13.0; `sysinfo` on the Mac | 0.9 ms per reading | no memory figure per job |
| App | tauri 2.13.1, static `ui` folder, no Node | panel stays as it is | memory growth over days not measured |
| Start at login | user's logon task; LaunchAgent | GPU, own COMSOL settings, no administrator | registration here not tested |
| Keep awake | `keepawake` 0.6.1 | both systems | user can still put the machine to sleep |

### Built differently

The first code of 2026-12-22. Exact versions are in `Cargo.lock`.

| Instead of | Built | Reason |
|---|---|---|
| `interprocess`: named pipe on Windows, socket on the Mac | a socket file in `~/.comsol-runner` on both, with `socket2` | one way without an access list of our own: the folder is closed to other users. A command with its answer takes 0.07 s [T] |
| `nvml-wrapper` for the GPU | `sysinfo`, which reads NVIDIA's cards as well | one crate less [T] |
| static pages without Node | React with Vite in Tauri | the owner named another app of theirs as the model |
| Tauri on the Mac | SwiftUI, connected to Rust by UniFFI 0.33 | asked for by the owner |
| only the system starts the engine | command and window start it, until `engine install` exists | nothing has to be installed for the first steps |

**The trap of section 3 is real:** `comsolq engine start | cat` did not end before the engine did, because the
engine held the pipe of whoever read the answer. Now the three standard handles are not passed on, and the
command ends after about a second [T]. `tools/check.py` tries it every time.

**Windows follow-up to section 3.** A [live COMSOL run](run-history.md#windows-engine-restart)
continued across two starts of a temporary task [T]. The first engine exited voluntarily.
Ending the task by force remains untested.

## Changes to the plan

1. Only the system starts the engine. CLI, app and bridge ask Task Scheduler or launchd for it and never start it as their own child.
2. The pipe's access list names the user only: no logon session, no denial of NETWORK.
3. The bridge call gets a fixed path, `-T`, `BatchMode` and `ServerAliveInterval`, and goes over an address that works from everywhere, such as one of Tailscale. Both sides send their protocol version first.
4. COMSOL gets its own output files, `CREATE_NO_WINDOW` and a job object or process group. No breakaway flag, no `DETACHED_PROCESS`, no inherited standard handles.
5. The task needs normal priority, no 72-hour limit and a repeating trigger; the LaunchAgent needs `ProcessType` `Interactive`.
6. The panel receives its state through a `Channel`. The draft's HTTP rules (token, Host, Origin) are no longer needed.

**First tests, before more code is written:** (a) from Windows, `ssh -T mac` to a user-only socket; (b) restart the engine as a task, and as a LaunchAgent, during a short COMSOL run; (c) leave the panel open for a day and watch its memory.
