# agent-ask

Ask the user a multiple-choice question from an AI agent, and keep every answer in the
project, so later sessions never ask again.

An agent that has to choose between options either guesses or stops the work with a
question in prose. `agent-ask` gives it one command that puts the question in front of the
user as a list of options, and one file that remembers the answer. Wired into omp, Claude
Code and Codex, the agent asks before a decision that matters and reuses what you already
answered.

```console
$ agent-ask ask "Which database stores the job queue?" "Postgres" "SQLite" \
    --checked "no db in Cargo.toml, no ADR in docs" \
    --why "sets migrations and hosting" \
    --recommend Postgres
? Which database stores the job queue?
  Checked: no db in Cargo.toml, no ADR in docs
  Why it matters: sets migrations and hosting
  Recommend: Postgres
> Postgres (recommended)
  SQLite
  Other (type your own)
  Send back: check more first
Postgres
Saved to /home/me/service/.agent-ask/answers.md
Wired /home/me/service/AGENTS.md: later sessions load the answers through it
```

`Postgres` is stdout: the answer, nothing else. The two lines after it are stderr.
The answer, with the reasoning it rested on, is now in `.agent-ask/answers.md`:

```markdown
## Which database stores the job queue?
- Asked: 2026-11-30 by omp
- Options: Postgres · SQLite
- Checked: no db in Cargo.toml, no ADR in docs
- Why: sets migrations and hosting
- Recommend: Postgres
- Answer: Postgres
```

and `AGENTS.md` imports that file, so the next session starts already knowing it.

## What the research found

- **omp, Claude Code and Codex each have a native question tool** (`ask`, `AskUserQuestion`,
  `request_user_input`). None of them remembers an answer past the session, so the next
  session asks again. That memory is what `agent-ask` adds.
- **Where a command can reach the user's terminal differs by harness.** omp's bash tool with
  `pty: true` hands the command a real PTY (verified: `isatty` on 0/1/2, `TERM=xterm-256color`).
  Without `pty` omp runs the command in its own session, where `/dev/tty` fails with `ENXIO`.
  Claude Code's Bash tool has no terminal at all (open issues
  [#26353](https://github.com/anthropics/claude-code/issues/26353),
  [#9881](https://github.com/anthropics/claude-code/issues/9881)). Codex starts `tty: true`
  commands in a PTY that only the model writes to.
- **So `agent-ask` asks in the terminal where there is one**, and elsewhere saves the answer
  the harness's own tool collected: `agent-ask record`. The instruction it installs per
  harness tells the agent which way to use.
- **Recall needs no hook.** omp and Claude Code expand `@path` imports in the instruction
  files they load. The first answer in a project adds one such import to the project's
  `AGENTS.md` and `CLAUDE.md`. Codex does not expand imports; there the same block is a
  pointer the agent reads, or it runs `agent-ask recall`.
- **Prior art** ([AUQ](https://github.com/paulp-o/ask-user-questions-mcp),
  [codex-ask-user](https://github.com/blhsing/codex-ask-user)) is an MCP server that needs
  configuration in every harness, long tool timeouts, and often a second terminal to answer
  in. None of it keeps answers for later sessions.

## Install

**Prebuilt binary.** Download `agent-ask-<version>-<target>.tar.gz` for your platform from
the [latest release](https://github.com/benjaminjamesxyz/agent-ask/releases/latest) and
check it against `SHA256SUMS`. Then unpack it and let the binary install itself:

```bash
tar -xzf agent-ask-0.1.0-x86_64-unknown-linux-gnu.tar.gz
./agent-ask-0.1.0-x86_64-unknown-linux-gnu/agent-ask install
agent-ask --version
```

Releases cover Linux and macOS, on x86_64 and arm64.

**From source.** You need Rust 1.100 or later.

```bash
git clone https://github.com/benjaminjamesxyz/agent-ask.git
cd agent-ask
cargo build --release
target/release/agent-ask install
```

`install` copies the binary to `~/.local/bin` (`--to DIR` elsewhere) and wires the agents it
finds in your home directory:

| What | Where | For |
| --- | --- | --- |
| skill | `~/.agents/skills/agent-ask/SKILL.md` | omp, Codex, Cursor, Gemini CLI, Copilot, OpenCode |
| link to the skill | `~/.claude/skills/agent-ask` | Claude Code, which reads only its own folder |
| instruction block | `~/.omp/agent/AGENTS.md` | omp: ask with bash `pty: true` |
| instruction block | `~/.claude/CLAUDE.md` | Claude Code: `AskUserQuestion`, then `record` |
| instruction block | `~/.codex/AGENTS.md` | Codex: `request_user_input`, then `record` |

A harness whose directory does not exist is skipped. `agent-ask uninstall` removes all of it.

## Commands

| Command | What it does |
| --- | --- |
| `agent-ask ask "Question?" ["Option A" "Option B" ...] REASONING` | Shows the reasoning, then the options; prints the chosen one on stdout and saves it. Any number of options; the recommended one is marked and preselected. A question without options gets a text box, prefilled with the recommendation. |
| `agent-ask ask --question "Q1?" --option A --option B REASONING --question "Q2?" REASONING` | Several questions in one terminal prompt, one after the other; one answer per line on stdout. |
| `agent-ask record "Question?" "Answer" [-o OPTION]... REASONING` | Saves an answer obtained another way: the harness's own question tool, a chat reply. |
| `agent-ask record --question "Q1?" --answer "A" REASONING --question "Q2?" --answer "C" REASONING` | Saves several answers obtained another way. |
| `agent-ask recall [QUERY] [--json]` | Prints the answers recorded for this project, or those matching `QUERY`. |
| `agent-ask init` | Adds the import of the answers file to this project's `AGENTS.md` and `CLAUDE.md`, creating `AGENTS.md` when neither exists. |
| `agent-ask install [--to DIR]` | Installs the binary and wires the agents. |
| `agent-ask uninstall [--to DIR]` | Removes what `install` added. |

`REASONING` is required for every question, so no question reaches you without the
agent's reasoning behind it:

| Flag | Says |
| --- | --- |
| `--checked TEXT` | what the agent looked at that did not settle the choice |
| `--why TEXT` | what the choice changes |
| `--recommend TEXT` | the agent's own answer: one of the options, or the start of a text box |

A call without them is refused. The reasoning is shown above the options and stored with
the answer, so a later session knows why the choice was made.

`ask` exits `3` when stdin and stderr are not a terminal (nothing is shown or saved; the
agent then asks with the harness's own tool and runs `record`), `4` when the user cancels
(a cancel saves nothing, not even questions already answered in that call), and `5` when
the user picks "Send back" because the reasoning did not convince them: stdout then holds
their note, and nothing is saved. Every other failure exits `1`. `recall` exits `0` also
when there is nothing to recall, so an agent can run it unconditionally.

## The answers file

Answers are Markdown in `<project root>/.agent-ask/answers.md`, where the project root is
the nearest directory with a `.git`, else the working directory.

- Oldest first. Asking a question again replaces the answer and keeps the old one as
  `Previously: SQLite (2026-11-12)`.
- Questions match when they differ only in case, whitespace or final punctuation.
- Hand edits survive the next write: the tool rewrites only the fields it knows.
- Commit it to share the project's decisions, or gitignore it to keep them yours.

## Development

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

`tests/ask_tty.rs` drives `ask` through a real pseudo-terminal made by util-linux `script`,
so it runs on Linux only. The text agents read lives in the constants of `src/main.rs`
(`POLICY`, `PROJECT_BLOCK`, `skill_text`). GitHub Actions runs the same checks on Linux and
macOS for every push; a `v<version>` tag that matches `Cargo.toml` publishes a release.

## Not in this version

- Hooks that record a question asked with the harness's own tool without the agent running
  `record` (a `PostToolUse` hook in Claude Code, `tool_result` in omp).
- Multi-select: several options of one question at once.
- A Windows build: `install` links the Claude Code skill with a symlink, which is Unix only.

## License

GNU General Public License v2. See [LICENSE](LICENSE).
