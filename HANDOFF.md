<!-- handoff:v1 -->
# Handoff: project-session-plan

Updated: 2026-11-30T11:50:02Z · branch `master` · no commits yet

> **Next agent:** read this whole file before changing anything, then run `handoff check`.
> Where this file and the repo disagree, trust the repo. Record every finding as you go
> with `handoff add`: a session can end at any moment.

## Goal
- agent-ask lets an AI agent ask the user a multiple-choice question and keeps every answer in the project so later sessions never re-ask; wired into omp, Claude Code and Codex — done when: cargo test green; agent-ask ask renders in omp's pty console and saves the answer; agent-ask install wires the three harnesses <!-- 2026-11-30T06:09:30Z no-head -->

## Next steps

## Tried and failed — do not retry
- MCP server as the transport — why it failed: needs config in every harness and long tool timeouts; the AUQ precedent falls back to a separate answering terminal; none of the prior art persists answers for later sessions <!-- 2026-11-30T06:09:30Z no-head -->

## Decisions — do not reopen without a new reason
- Answers live in Markdown at <project root>/.agent-ask/answers.md; the first answer adds an @import of that file to the project's AGENTS.md or CLAUDE.md — why: omp and Claude Code expand @imports in instruction files, so recall needs no hook and no model compliance; Markdown is hand-editable and reads cheap in context — rejected: JSON store plus per-harness session-start hooks <!-- 2026-11-30T06:09:30Z no-head -->
- CLI ask uses the terminal only where the shell tool provides a PTY (omp: pty true); Claude Code and Codex ask with their native question tool, then run agent-ask record — why: Claude Code's Bash has no tty (open issues 26353, 9881) and Codex's PTY takes input only from the model; omp without pty has no controlling terminal (probe: /dev/tty ENXIO) — rejected: MCP server transport (per-harness config, tool timeouts) and /dev/tty prompts <!-- 2026-11-30T06:09:30Z no-head -->
- Skill goes to ~/.agents/skills/agent-ask with a symlink from ~/.claude/skills — why: ~/.agents/skills is read by omp, Codex, Cursor, Gemini CLI, Copilot and OpenCode; Claude Code reads only ~/.claude/skills and follows symlinks — rejected: one copy of the skill per harness <!-- 2026-11-30T06:09:30Z no-head -->
- One ask or record call carries any number of questions and any number of options; zero options is a text box — why: user asked for more than two options and several pieces of info per question; native tools batch questions too (AskUserQuestion 4, request_user_input 3) — rejected: one question per call, minimum two options <!-- 2026-11-30T11:41:56Z no-head -->
- Every question must carry its reasoning: --checked (what was looked at), --why (what the choice changes), --recommend (the agent's own answer, one of the options or the text-box prefill); a call without them is refused; the user sees them above the options and can Send back (exit 5, note on stdout) — why: user asked that agent questions be based on proper reasoning; the tool cannot judge reasoning, so it requires the structure, shows it to the user and stores it with the answer — rejected: an optional --why note <!-- 2026-11-30T11:49:56Z no-head -->

## Rules and constraints

## Gotchas
- omp's non-pty bash runs in its own session: /dev/tty fails with ENXIO and TERM=dumb — workaround: run interactive programs with bash pty: true; fd 0/1/2 are then a real xterm-256color PTY <!-- 2026-11-30T06:09:30Z no-head -->
- Tests found four real bugs on first run: Entry::get looked only at the first field, normalize kept a trailing space before '?', set_block kept the old block body on replace, recall --json used lowercase field names — workaround: all fixed and pinned by unit tests; keep adding the assertion first <!-- 2026-11-30T06:19:48Z no-head -->
- A shell redirect (cmd > file) creates the file even when cmd prints nothing — workaround: assert the file is empty, not absent (tests/ask_tty.rs) <!-- 2026-11-30T06:19:48Z no-head -->

## Done — do not redo
- Rust CLI agent-ask: ask (inquire prompt, needs a PTY), record, recall [--json], init, install/uninstall [--to DIR]; answers in <project root>/.agent-ask/answers.md; the first answer adds an @import block to the project's AGENTS.md/CLAUDE.md — verified by: 19 tests green: 9 unit, 8 CLI, 2 driven through a real PTY with util-linux script (Down+Enter picks option 2, Ctrl+C exits 4); manual run in a PTY shows the rendered prompt <!-- 2026-11-30T06:19:47Z no-head -->
- Installed agent-ask 0.1.0: binary in ~/.local/bin, skill in ~/.agents/skills with a link from ~/.claude/skills, instruction blocks in ~/.omp/agent/AGENTS.md, ~/.claude/CLAUDE.md and ~/.codex/AGENTS.md — verified by: agent-ask --version on PATH; omp skill list shows agent-ask; handoff and graphify content in the edited files untouched <!-- 2026-11-30T06:21:52Z no-head -->
- Multi-question form: ask --question/--option/--why per question, record --question/--answer/--option; short positional form kept; stdout one answer per line; (i/n) counter; cancel saves nothing; same question twice refused; install reports updated vs added — verified by: 24 tests green after the last edit (11 unit, 9 CLI, 4 PTY: batch of list, single option and text box answered through a real terminal); live omp pty console shows (1/2) with three options <!-- 2026-11-30T11:41:56Z no-head -->
- Reasoning made mandatory and visible: three flags per question, recommendation marked and preselected, Send back row with note on stdout (exit 5), Checked/Why/Recommend stored and recalled; policy, skill and README updated; reinstalled — verified by: 27 tests green after the last edit (12 unit, 9 CLI, 6 PTY: reasoning shown, Enter takes the recommendation, prefilled text box, send back exits 5 with the note); live omp pty console shows the reasoned prompt <!-- 2026-11-30T11:49:56Z no-head -->

## How to verify
- Full check — run: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` — expect: clippy clean, 27 tests pass (needs util-linux script for the PTY tests) <!-- 2026-11-30T11:50:02Z no-head -->
- Reasoned prompt renders in omp — run: `bash with pty true: timeout 6 agent-ask ask "Probe?" "Alpha" "Beta" --checked "nothing settles it yet" --why "it changes the probe" --recommend Beta` — expect: Checked, Why it matters and Recommend lines, then the options with Beta (recommended) preselected, Other and Send back; exit 124 from timeout <!-- 2026-11-30T11:50:02Z no-head -->

## Open questions
