# How can the runner reach an AI agent?

An agent hands in a job and ends its turn. Hours later the job is done. Who tells the agent? Read on
2026-12-22 in the official pages of both products, checked against the versions on the Windows
machine (Claude Code 2.1.346, the desktop app uses 2.1.354; Codex 0.179.0-alpha.5.1 in its desktop
app). **No agent was woken as a test.** The rules made from this are in the
[design](../../plan/design.md#how-an-ai-agent-controls-the-runner).

## Short answer

| Agent | Way | Setup | Certainty |
|---|---|---|---|
| Claude Code | It starts `comsolq wait` as a background command and ends its turn. When the command ends, Claude Code goes on by itself. | none | the description of its Bash tool says so |
| Claude Code, if it forgot to wait | A hook starts the waiting after every `comsolq submit` and wakes the session | one entry in the settings, only with the owner's yes | [documented](https://code.claude.com/docs/en/hooks) |
| Codex | The engine calls `codex queue --thread ID --message TEXT` | the `codex` command must be found | [documented](https://learn.chatgpt.com/docs/developer-commands?surface=cli) |
| any, session closed | The message waits. The next session of the project gets it on top of the first answer of `comsolq` | none | our own part |

## Claude Code

- **Background commands** keep running after the turn. In a session of a person, in the terminal, the
  desktop app or VS Code, they [have no time limit](https://code.claude.com/docs/en/tools-reference#time-limit-for-background-commands).
  In an unattended one (`claude -p`, cloud) they end after 30 minutes, or after up to 2 hours if the
  agent asks for it. They end with the session.
- **Hook with `asyncRewake`.** It runs in the background, and when it ends with exit code 2 it
  "[wakes an idle session immediately](https://code.claude.com/docs/en/hooks#limitations)". Its text is
  shown to the agent. Its `timeout` counts, so it has to be long. Draft, not tried:

  ```json
  {
    "hooks": {
      "PostToolUse": [{
        "matcher": "Bash",
        "hooks": [{
          "type": "command", "if": "Bash(comsolq submit *)",
          "command": "comsolq wait --wake", "asyncRewake": true, "timeout": 604800
        }]
      }],
      "SessionStart": [{ "hooks": [{ "type": "command", "command": "comsolq inbox" }] }]
    }
  }
  ```

  The PowerShell tool needs the same entry with `PowerShell(comsolq submit *)`. What a `SessionStart`
  hook prints is given to the agent before its first turn.
- **The inbox of a session.** Every session has a [pipe](https://code.claude.com/docs/en/cross-session-messaging#the-sessions-inbox-socket),
  and a message to an idle one starts a new turn. A script finds it in
  `CLAUDE_CODE_MESSAGING_SOCKET` and proves itself with `CLAUDE_CODE_MESSAGING_TOKEN`. How the
  message itself must look is not documented, so the runner does not use it. It would be the most
  direct way: worth another look when the page says more.
- **Not usable:** channels are a research preview and must be started with an option. `claude -p
  --resume` writes into the same history as the open session, and messages can get lost.
- The session is named by `CLAUDE_CODE_SESSION_ID` in every command the agent runs. Seen on this
  machine, not found in the documentation.

## Codex

- **`codex queue`** puts a message into a session and starts a turn if the session is idle. It is part
  of the stable commands since [0.149.0](https://github.com/openai/codex/releases/tag/rust-v0.149.0).
  A busy session gets the message at the end of its turn, an interrupted one with its next turn.
- **Exit code 0 means stored, not read.** The session looks every 10 seconds
  ([source](https://github.com/openai/codex/blob/rust-v0.179.0/codex-rs/ext/queue/src/service.rs)).
  A chat the desktop app has unloaded may take much longer: on one Mac
  [3 of 7 messages took 4.5 to 18 minutes](https://github.com/openai/codex/issues/61773). Sending again
  would start a second turn. So the runner needs a receipt of its own.
- The text arrives as if the user had typed it. It must therefore contain only the runner's own
  words, never raw lines of a log.
- `--resume` also reaches a closed session ([0.166.0](https://github.com/openai/codex/releases/tag/rust-v0.166.0)),
  but needs the installed command line version.
- **Nothing else wakes it:** not the end of a background command
  ([issue](https://github.com/openai/codex/issues/32188)), not [hooks](https://learn.chatgpt.com/docs/hooks),
  not messages of an MCP server. `codex exec resume` is refused while the session is open elsewhere.
- The session is named by `CODEX_THREAD_ID` in every command Codex runs, since
  [0.95.0](https://github.com/openai/codex/releases/tag/rust-v0.95.0).
- On this machine `codex` is not on the path. The desktop app has it in its own folder, whose name
  changes with every update: `(Get-AppxPackage OpenAI.Codex).InstallLocation` plus
  `\app\resources\codex.exe`. It has to be looked up for each call.

## From inside a sandbox

An agent may run its commands with fewer rights than the user has. Then `comsolq` might not reach the engine,
whose pipe accepts only the owner's account. Read on 2026-12-22, **nothing of it was tried**.

| Agent | Its sandbox | What `comsolq` needs |
|---|---|---|
| Codex on Windows, `sandbox = "elevated"` as set on this PC | Commands run under a [separate local account](https://openai.com/index/building-codex-windows-sandbox/), `CodexSandboxOffline` or `CodexSandboxOnline`. Pipes are not mentioned, but one that names only the owner's account should refuse them. | a rule |
| Codex on the Mac | limits files and network. A [permission profile](https://learn.chatgpt.com/docs/permissions) can allow one Unix socket (beta). | the same rule |
| Claude Code | [off unless switched on](https://code.claude.com/docs/en/sandboxing.md), and only on macOS, Linux and WSL2 | nothing. If it is switched on: `"sandbox": { "excludedCommands": ["comsolq *"] }` in the [settings](https://code.claude.com/docs/en/sandbox-setup.md) |

The rule for Codex goes into `~/.codex/rules/default.rules`, and Codex has to be started again:

```text
prefix_rule(pattern = ["comsolq"], decision = "allow")
```

- It makes `comsolq` with all its subcommands run outside the sandbox and without a question; the feature is
  marked as experimental ([rules](https://learn.chatgpt.com/docs/agent-configuration/rules.md)).
- A line of plain commands joined by `&&`, `;` or `|` is taken apart, and every part needs its own rule. A line
  with variables, wildcards or redirection counts as one script, which the rule does not cover. PowerShell is not
  mentioned. So agents call `comsolq` alone.
- To test it without running anything:
  `codex execpolicy check --pretty --rules ~/.codex/rules/default.rules -- comsolq list`.
- Letting the sandbox accounts use the pipe would be the other way. It would open the runner to every command in
  the sandbox instead of one, so the rule is better.

**Where the runner is installed.** The desktop apps of both agents are packaged apps on this PC (`Claude`,
`OpenAI.Codex`). What such an app creates in AppData, Windows keeps in a
[private copy](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes) that
other programs do not see. So the runner lives in `~/.comsol-runner/` and not in AppData.

## What follows for the runner

1. The agent hands in and ends its turn. It does not have to ask again and again.
2. One message for everything it handed in together, so one new turn instead of ten.
3. The message is saved before it is sent, and counts as read only when a `comsolq` command of that
   session has printed it.
4. For a closed session the message waits until the next one of the project asks for anything.

## To try, with sessions made for it

Step 8 of [M1](../../plan/roadmap.md#m1-engine-and-commands-on-windows):

- An idle Claude Code session in the desktop app goes on when `comsolq wait` ends after 3 hours.
- The hook above, also when the agent waits itself: it must not be told twice.
- `codex queue` with the desktop app's own `codex.exe`: a chat in front, one in the background, one
  not opened for a day.
- The computer sleeps in between.
- `comsolq` from Codex in its sandbox, with the rule above: alone, chained with `&&`, and in PowerShell.
