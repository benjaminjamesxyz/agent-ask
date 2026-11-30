//! `agent-ask`: multiple-choice questions from an AI agent to the user, with every
//! answer kept in the project so later sessions never ask again.
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// First line of every block this tool writes into an instruction file or the skill.
const MARKER: &str = "<!-- agent-ask v1 -->";
const MARKER_END: &str = "<!-- /agent-ask v1 -->";
const STORE_DIR: &str = ".agent-ask";
const STORE_FILE: &str = "answers.md";
/// Last choice of every `ask`: the user types an answer instead of picking one.
const OTHER: &str = "Other (type your own)";
/// Choice after `OTHER` when a question has options: the reasoning did not convince.
const SEND_BACK: &str = "Send back: check more first";
/// `ask` exit code when no terminal can show the question.
const NO_TERMINAL: i32 = 3;
/// `ask` exit code when the user cancels.
const CANCELLED: i32 = 4;
/// `ask` exit code when the user sends the questions back; stdout holds their note.
const SENT_BACK: i32 = 5;
/// Characters a reason needs at least, so that "n/a" is not one.
const MIN_REASON: usize = 12;
const SKILL_NAME: &str = "agent-ask";

const USAGE: &str = r#"agent-ask — ask the user questions with options and keep the answers for later sessions

USAGE
  agent-ask ask "Question?" ["Option A" "Option B" ...] REASONING
  agent-ask ask --question "Q1?" [--option A --option B] REASONING --question "Q2?" ...
         Show the questions in the terminal, one after the other: a list to pick from,
         or a text box for a question without options. Print one answer per line on
         stdout and save them. Needs a terminal: exit 3 without one, exit 4 when the
         user cancels, exit 5 when the user sends the questions back (stdout has the note).
  agent-ask record "Question?" "Answer" [-o OPTION]... REASONING
  agent-ask record --question "Q1?" --answer "A" [-o OPTION]... REASONING --question "Q2?" --answer "C"
         Save answers obtained another way: the harness's own question tool, a chat reply.

REASONING is required for every question, and the user sees it before answering:
  --checked TEXT   what you looked at that did not settle the choice
  --why TEXT       what the choice changes
  --recommend TEXT your own answer: one of the options, or the text a question
                   without options starts with

  agent-ask recall [QUERY] [--json]
         Print the answers recorded for this project, or only those matching QUERY.
  agent-ask init
         Point this project's AGENTS.md and CLAUDE.md at the answers file, so every
         session loads it.
  agent-ask install [--to DIR]
         Copy the binary to DIR (default ~/.local/bin) and wire the skill and the
         instructions of omp, Claude Code and Codex.
  agent-ask uninstall [--to DIR]
         Remove the skill, the instructions and the binary in DIR (default ~/.local/bin).
  agent-ask --help | --version

Answers are stored as Markdown in <project root>/.agent-ask/answers.md."#;

const NO_TERMINAL_HELP: &str = r#"agent-ask: no terminal can show these questions (stdin and stderr must be the user's terminal).
Ask with the harness's own question tool (AskUserQuestion, request_user_input, ask), showing the same reasoning, then save the answers:
  agent-ask record "Question?" "Answer" --checked TEXT --why TEXT --recommend TEXT"#;

const KEYS: &str = "↑/↓ choose · type to filter · Enter select · Esc or Ctrl+C cancel";

/// Everything in the answers file above the first question.
const PREAMBLE: &str = r#"<!-- agent-ask v1 -->
# Answered questions

Questions the user already answered in this project, oldest first. Reuse these answers
instead of asking again; ask again only when an answer may be stale. Maintained by
`agent-ask`; hand edits are kept."#;

/// The block added to a project's instruction files. omp and Claude Code inline the
/// file through the `@` import; other agents read the pointer.
const PROJECT_BLOCK: &str = r#"<!-- agent-ask v1 -->
Questions the user already answered in this project: @.agent-ask/answers.md
When that file is not inlined above, read it (or run `agent-ask recall`) before asking the
user anything, and do not re-ask a question it already answers unless the answer may be stale.
<!-- /agent-ask v1 -->"#;

/// The policy every harness gets; `{HOW}` and `{FALLBACK}` are filled in per harness.
const POLICY: &str = r#"MUST ask the user before choosing between materially different options: language, stack, framework, architecture, data model, scope, design style, test strategy, or any deletion or other hard-to-reverse step. MUST NOT ask what the code, docs or conventions already settle, MUST NOT ask for permission for routine steps, and MUST NOT ask more than three questions for one task.
1. Check first: the answers recorded for this project sit in the project instructions (`@.agent-ask/answers.md`); when they are not there, run `agent-ask recall`. Reuse a recorded answer and say so; ask again only when it may be stale.
2. Reason before you ask, and show it. Look in the code, the docs and the conventions first. Every question MUST carry what you checked that did not settle it (`--checked`), what the choice changes (`--why`) and your own answer (`--recommend`, one of the options): the user sees all three before answering, and a call without them is refused. Ask with concrete questions, each with mutually exclusive options; related questions go in one call. {HOW}
3. {FALLBACK} A question the user sends back (exit 5) comes with their note: look up what you missed, then ask again with better reasoning or decide yourself.
Subagents never ask: they list open questions in their final answer."#;

const RECORD_EXAMPLE: &str = "`agent-ask record \"Which database?\" \"Postgres\" --option Postgres --option SQLite --checked \"no db in Cargo.toml, no ADR in docs\" --why \"sets migrations and hosting\" --recommend Postgres`";
const RECORD_MANY_EXAMPLE: &str = "`agent-ask record --question \"Q1?\" --answer \"A\" --checked \"...\" --why \"...\" --recommend \"A\" --question \"Q2?\" --answer \"C\" --checked \"...\" --why \"...\" --recommend \"C\"`";
const ASK_EXAMPLE: &str = "`agent-ask ask \"Which database?\" \"Postgres\" \"SQLite\" --checked \"no db in Cargo.toml, no ADR in docs\" --why \"sets migrations and hosting\" --recommend Postgres`";
const ASK_MANY_EXAMPLE: &str = "`agent-ask ask --question \"Which database?\" --option Postgres --option SQLite --checked \"...\" --why \"...\" --recommend Postgres --question \"Service name?\" --checked \"...\" --why \"...\" --recommend billing-api`";

/// What an agent does when its shell tool can give the questions a terminal.
const HOW_TTY: &str =
    "In a terminal the user can type into (omp: bash with `pty: true`; a real terminal) run ";
/// What an agent does when only the harness's own question tool can reach the user.
fn how_native(tool: &str, shape: &str) -> String {
    format!(
        "Ask with `{tool}` ({shape}), the reasoning in the question and the options, then save the answers: {RECORD_EXAMPLE}, or for several questions {RECORD_MANY_EXAMPLE}."
    )
}

/// Where the harness's question tool is available.
#[derive(Clone, Copy)]
enum Harness {
    Omp,
    Claude,
    Codex,
    /// The shared skill, which lists every harness.
    Any,
}

impl Harness {
    fn how(self) -> String {
        match self {
            Self::Omp => format!(
                "Run bash with `pty: true` and a long timeout: {ASK_EXAMPLE}; several related questions go in one call: {ASK_MANY_EXAMPLE}. Stdout has one answer per line; they are saved to `{STORE_DIR}/{STORE_FILE}`."
            ),
            Self::Claude => how_native(
                "AskUserQuestion",
                "2-4 options per question, up to 4 questions per call",
            ),
            Self::Codex => how_native(
                "request_user_input",
                "2-3 options per question, up to 3 questions per call; Plan mode, or Default mode with `default_mode_request_user_input` set in `~/.codex/config.toml`",
            ),
            Self::Any => format!(
                "{HOW_TTY}{ASK_EXAMPLE}, or several questions at once: {ASK_MANY_EXAMPLE}; stdout has one answer per line and they are saved. Elsewhere {}",
                how_native(
                    "the harness's own: `AskUserQuestion` in Claude Code, `request_user_input` in Codex, `ask` in omp",
                    "2-4 options per question"
                )
            ),
        }
    }

    fn fallback(self) -> &'static str {
        match self {
            Self::Omp => {
                "Exit 3 means bash ran without a pty: ask with the `ask` tool instead, then `agent-ask record \"Question?\" \"Answer\"`. Exit 4 means the user cancelled: proceed on your best judgment and say what you assumed."
            }
            Self::Claude => {
                "Without `AskUserQuestion` (headless runs, the SDK) decide yourself and say what you assumed."
            }
            Self::Codex => {
                "Without `request_user_input` (as in `codex exec`) decide yourself and say what you assumed."
            }
            Self::Any => {
                "`agent-ask ask` exits 3 when no terminal can show the question: ask with the harness's own question tool, then `agent-ask record \"Question?\" \"Answer\"`. Exit 4 means the user cancelled: proceed on your best judgment and say what you assumed."
            }
        }
    }
}

fn policy(harness: Harness) -> String {
    POLICY
        .replace("{HOW}", &harness.how())
        .replace("{FALLBACK}", harness.fallback())
}

fn global_block(harness: Harness) -> String {
    format!(
        "{MARKER}\n## Ask before deciding (`{SKILL_NAME}`)\n{}\nDetails: `~/.agents/skills/{SKILL_NAME}/SKILL.md`.\n{MARKER_END}",
        policy(harness)
    )
}

fn skill_text() -> String {
    format!(
        r#"---
name: {SKILL_NAME}
description: Ask the user one or more multiple-choice or free-text questions before a decision that is materially divergent or hard to reverse (language, stack, framework, architecture, data model, scope, design style, test strategy, deletions), and reuse the answers already recorded for the project. Use when a request leaves a choice open that the code, docs and conventions do not settle, when planning a feature or a stack, or when asked to clarify, confirm a choice or ask the user.
metadata:
  version: "{VERSION}"
---
{MARKER}
# Ask before deciding (`{SKILL_NAME}`)

{}

## Writing the questions
- Look before asking: search the code, the docs and the conventions. `--checked` says what you looked at; a question that the code or the docs already answer is a bug, not a question.
- One decision per question. The user reads it cold: name the thing being chosen ("Which database stores the job queue?").
- As many options as the choice really has, of a few words each. An option may add its trade-off after a dash.
- `--why` says what the choice changes. `--recommend` is your own answer, one of the options: the prompt starts on it, and Enter accepts it.
- A question without options is a text box, prefilled with `--recommend`: use it for a name, a number or a version.
- Related questions go in one call, answered one after the other. Stop after three questions for one task; decide the rest yourself and say what you assumed.
- The user can send a thinly reasoned question back (exit 5, their note on stdout): look up what you missed before asking again.

## Commands
| Command | Use |
| --- | --- |
| `agent-ask ask "Question?" "A" "B" --checked TEXT --why TEXT --recommend A` | Terminal only: one question, its reasoning above the options. Shows the options, prints the answer on stdout, saves it. Exit 3 = no terminal, 4 = cancelled, 5 = sent back. |
| `agent-ask ask --question "Q1?" --option A --question "Q2?" --option C` | Terminal only: several questions in one go, each with its reasoning; one answer per line on stdout. |
| `agent-ask record "Question?" "Answer" --checked TEXT --why TEXT --recommend A` | Saves an answer obtained another way. |
| `agent-ask record --question "Q1?" --answer "A" --question "Q2?" --answer "C"` | Saves several answers obtained another way, each with its reasoning. |
| `agent-ask recall [QUERY] [--json]` | Prints the answers recorded for this project. |
| `agent-ask init` | Adds the import of the answers file to this project's AGENTS.md and CLAUDE.md. |

## Files
Answers are Markdown in `<project root>/{STORE_DIR}/{STORE_FILE}`, oldest first. Asking a recorded
question again replaces the answer and keeps the old one as `Previously`. Edit the file by hand
to correct or retire an answer."#,
        policy(Harness::Any)
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("agent-ask: {message}");
            1
        }
    };
    ExitCode::from(code as u8)
}

fn run(args: &[&str]) -> Result<i32, String> {
    match args {
        [] | ["--help" | "-h" | "help"] => {
            print!("{USAGE}");
            Ok(0)
        }
        ["--version" | "-V"] => {
            println!("{SKILL_NAME} {VERSION}");
            Ok(0)
        }
        ["ask", rest @ ..] => ask(rest),
        ["record", rest @ ..] => record(rest),
        ["recall", rest @ ..] => recall(rest),
        ["init"] => {
            let changed = wire_project(&project_root()?, true)?;
            if changed.is_empty() {
                println!("Already wired.");
            }
            for path in &changed {
                println!("Wired {}", path.display());
            }
            Ok(0)
        }
        ["install", rest @ ..] => install(rest),
        ["uninstall", rest @ ..] => uninstall(rest),
        [unknown, ..] => Err(format!("unknown command `{unknown}`\n\n{USAGE}")),
    }
}

/// Whether a call asks the user (`ask`) or records answers given elsewhere (`record`).
#[derive(Clone, Copy)]
enum Kind {
    Ask,
    Record,
}

/// One question of a call, with the reasoning behind it.
#[derive(Debug, PartialEq, Eq)]
struct Question<'a> {
    text: &'a str,
    /// Empty for a question the user answers in a text box.
    options: Vec<&'a str>,
    /// What was looked at that did not settle the choice.
    checked: Option<&'a str>,
    /// What the choice changes.
    why: Option<&'a str>,
    /// The agent's own answer: an option, or the start of a text box.
    recommend: Option<&'a str>,
    /// Only `record`: the answer the user gave elsewhere.
    answer: Option<&'a str>,
}

impl<'a> Question<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            options: Vec::new(),
            checked: None,
            why: None,
            recommend: None,
            answer: None,
        }
    }
}

/// The questions of a call. The short form is `ask "Question?" "A" "B"` and
/// `record "Question?" "Answer"`. The long form starts each question with `--question`
/// and repeats `--option`, `--checked`, `--why`, `--recommend` and (for `record`)
/// `--answer` per question.
fn parse_questions<'a>(args: &'a [&'a str], kind: Kind) -> Result<Vec<Question<'a>>, String> {
    let mut questions: Vec<Question<'a>> = Vec::new();
    let mut positional: Vec<&'a str> = Vec::new();
    // Flags met before any `--question` belong to the short form's question.
    let mut short = Question::new("");
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if *arg == "--" {
            positional.extend_from_slice(&args[index + 1..]);
            break;
        }
        let Some((name, inline)) = flag(arg) else {
            if arg.starts_with('-') && *arg != "-" {
                return Err(format!(
                    "unknown flag `{arg}`; put `--` before a value that starts with `-`\n\n{USAGE}"
                ));
            }
            positional.push(arg);
            index += 1;
            continue;
        };
        if name == "--answer" && matches!(kind, Kind::Ask) {
            return Err(format!("unknown flag `{arg}`\n\n{USAGE}"));
        }
        let value = match inline {
            Some(value) => value,
            None => args
                .get(index + 1)
                .copied()
                .ok_or_else(|| format!("`{arg}` needs a value\n\n{USAGE}"))?,
        };
        if name == "--question" {
            questions.push(Question::new(value));
        } else {
            let question = questions.last_mut().unwrap_or(&mut short);
            match name {
                "--option" => question.options.push(value),
                "--answer" => question.answer = Some(value),
                "--checked" => question.checked = Some(value),
                "--recommend" => question.recommend = Some(value),
                _ => question.why = Some(value),
            }
        }
        index += if inline.is_some() { 1 } else { 2 };
    }
    if questions.is_empty() {
        let Some((text, rest)) = positional.split_first() else {
            return Err(match kind {
                Kind::Ask => format!("ask needs a question, like: {ASK_EXAMPLE}\n\n{USAGE}"),
                Kind::Record => format!(
                    "record needs a question and an answer, like: agent-ask record \"Which database?\" \"Postgres\"\n\n{USAGE}"
                ),
            });
        };
        short.text = text;
        if matches!(kind, Kind::Record) {
            if rest.len() > 1 {
                return Err(format!(
                    "record takes one question and one answer; several go with `--question`: {RECORD_MANY_EXAMPLE}\n\n{USAGE}"
                ));
            }
            short.answer = short.answer.or_else(|| rest.first().copied());
        } else {
            short.options.extend_from_slice(rest);
        }
        questions.push(short);
    } else if !positional.is_empty() {
        return Err(format!(
            "values without a flag cannot be mixed with `--question`\n\n{USAGE}"
        ));
    }
    Ok(questions)
}

/// The flag an argument names, with its value when written as `--flag=value`.
fn flag(arg: &str) -> Option<(&'static str, Option<&str>)> {
    let (name, value) = arg
        .split_once('=')
        .map_or((arg, None), |(name, value)| (name, Some(value)));
    let name = match name {
        "--question" | "-q" => "--question",
        "--option" | "-o" => "--option",
        "--answer" | "-a" => "--answer",
        "--checked" | "-c" => "--checked",
        "--recommend" | "-r" => "--recommend",
        "--why" => "--why",
        _ => return None,
    };
    Some((name, value))
}

/// A question needs its text, its reasoning and no repeat; a recorded one also an answer.
fn check(questions: &[Question<'_>], kind: Kind) -> Result<(), String> {
    for (index, question) in questions.iter().enumerate() {
        if question.text.trim().is_empty() {
            return Err("the question must not be empty".into());
        }
        if matches!(kind, Kind::Record)
            && question
                .answer
                .is_none_or(|answer| answer.trim().is_empty())
        {
            return Err(format!(
                "record needs an answer for every question, like: {RECORD_EXAMPLE}\n\n{USAGE}"
            ));
        }
        for (name, text, example) in [
            (
                "checked",
                question.checked,
                "no db in Cargo.toml, no ADR in docs",
            ),
            ("why", question.why, "sets migrations and hosting"),
        ] {
            if thin(text) {
                return Err(format!(
                    "every question needs its reasoning: --{name} in a sentence, like --{name} \"{example}\"\n\n{USAGE}"
                ));
            }
        }
        let recommend = question.recommend.map_or("", str::trim);
        if recommend.is_empty() {
            return Err(format!(
                "every question needs your own answer: --recommend names the option you recommend, like --recommend \"{}\"\n\n{USAGE}",
                question.options.first().copied().unwrap_or("billing-api")
            ));
        }
        if !question.options.is_empty()
            && !question
                .options
                .iter()
                .any(|option| option.trim() == recommend)
        {
            return Err(format!(
                "the recommendation \"{recommend}\" is not one of the options of \"{}\"\n\n{USAGE}",
                question.text
            ));
        }
        if questions[..index]
            .iter()
            .any(|other| same_question(other.text, question.text))
        {
            return Err(format!(
                "the same question appears twice: \"{}\"",
                question.text
            ));
        }
    }
    Ok(())
}

/// Whether a reason is missing or too short to say anything.
fn thin(text: Option<&str>) -> bool {
    text.is_none_or(|text| text.trim().chars().count() < MIN_REASON)
}

/// Ask in the terminal. Stdout gets one answer per line and nothing else, so a caller
/// can capture them; on exit 5 it holds the user's note instead.
fn ask(args: &[&str]) -> Result<i32, String> {
    let questions = parse_questions(args, Kind::Ask)?;
    check(&questions, Kind::Ask)?;
    // Only prompt on the user's own terminal: anything else would draw over a harness UI.
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        eprintln!("{NO_TERMINAL_HELP}");
        return Ok(NO_TERMINAL);
    }
    let mut answers = Vec::with_capacity(questions.len());
    for (index, question) in questions.iter().enumerate() {
        // A cancel or a send-back ends the whole call: nothing is saved, not even for
        // questions already answered.
        let answer = match prompt(question, index, questions.len())? {
            Ok(answer) => answer,
            Err(Refusal::Cancelled) => return Ok(cancelled()),
            Err(Refusal::SentBack(note)) => return Ok(sent_back(&note)),
        };
        answers.push(answer);
    }
    let (path, wired) = save(&answers)?;
    for answer in &answers {
        println!("{}", answer.text);
    }
    report_saved(&path, &wired);
    Ok(0)
}

/// Why a question ended without an answer.
enum Refusal {
    Cancelled,
    /// The reasoning did not convince the user; the note says what is missing.
    SentBack(String),
}

/// Put one question to the user, its reasoning first: the options with "Other" and
/// "Send back" after them, or a text box when it has no option.
fn prompt<'a>(
    question: &'a Question<'_>,
    index: usize,
    total: usize,
) -> Result<Result<Answer<'a>, Refusal>, String> {
    let lead = if total > 1 {
        format!("({}/{total}) ", index + 1)
    } else {
        String::new()
    };
    let mut message = format!("{lead}{}", question.text);
    for (label, text) in [
        ("Checked", question.checked),
        ("Why it matters", question.why),
        ("Recommend", question.recommend),
    ] {
        if let Some(text) = text {
            message.push_str(&format!("\n{label}: {text}"));
        }
    }
    if question.options.is_empty() {
        let text = typed_answer(&message, question.recommend)?;
        return Ok(text
            .map(|text| answer_of(question, text))
            .ok_or(Refusal::Cancelled));
    }
    let recommend = question.recommend.map_or("", str::trim);
    let recommended = question
        .options
        .iter()
        .position(|option| option.trim() == recommend);
    let mut choices: Vec<String> = question
        .options
        .iter()
        .map(|option| option.to_string())
        .collect();
    if let Some(index) = recommended {
        choices[index].push_str(" (recommended)");
    }
    choices.push(OTHER.to_owned());
    choices.push(SEND_BACK.to_owned());
    let picked = match inquire::Select::new(&message, choices)
        .with_starting_cursor(recommended.unwrap_or(0))
        .with_help_message(KEYS)
        .raw_prompt()
    {
        Ok(picked) => picked,
        Err(
            inquire::InquireError::OperationCanceled | inquire::InquireError::OperationInterrupted,
        ) => return Ok(Err(Refusal::Cancelled)),
        Err(err) => return Err(format!("cannot show the question: {err}")),
    };
    if picked.index >= question.options.len() {
        if picked.value == OTHER {
            let text = typed_answer(&message, None)?;
            return Ok(text
                .map(|text| answer_of(question, text))
                .ok_or(Refusal::Cancelled));
        }
        let note = inquire::Text::new("What is missing? (Enter sends back without a note)")
            .prompt()
            .unwrap_or_default();
        return Ok(Err(Refusal::SentBack(note.trim().to_owned())));
    }
    Ok(Ok(answer_of(
        question,
        question.options[picked.index].to_owned(),
    )))
}

/// The answer `text` to `question`, in the shape the store keeps.
fn answer_of<'a>(question: &'a Question<'_>, text: String) -> Answer<'a> {
    Answer {
        question: question.text,
        text,
        options: &question.options,
        checked: question.checked,
        why: question.why,
        recommend: question.recommend,
    }
}

/// A text box under `message`, starting from `prefill`; `None` when the user cancels.
fn typed_answer(message: &str, prefill: Option<&str>) -> Result<Option<String>, String> {
    loop {
        let prompt = inquire::Text::new(message)
            .with_placeholder("Your answer")
            .with_help_message(KEYS);
        let prompt = match prefill {
            Some(text) => prompt.with_initial_value(text),
            None => prompt,
        };
        match prompt.prompt() {
            Ok(text) if text.trim().is_empty() => eprintln!("Type an answer, or cancel."),
            Ok(text) => return Ok(Some(text.trim().to_owned())),
            Err(
                inquire::InquireError::OperationCanceled
                | inquire::InquireError::OperationInterrupted,
            ) => return Ok(None),
            Err(err) => return Err(format!("cannot read the answer: {err}")),
        }
    }
}

fn cancelled() -> i32 {
    eprintln!("agent-ask: cancelled by the user; nothing was saved.");
    CANCELLED
}

fn sent_back(note: &str) -> i32 {
    if !note.is_empty() {
        println!("{note}");
    }
    eprintln!("agent-ask: the user sent the questions back; nothing was saved.");
    SENT_BACK
}

fn record(args: &[&str]) -> Result<i32, String> {
    let questions = parse_questions(args, Kind::Record)?;
    check(&questions, Kind::Record)?;
    let answers: Vec<Answer<'_>> = questions
        .iter()
        .map(|question| answer_of(question, question.answer.unwrap_or_default().to_owned()))
        .collect();
    let (path, wired) = save(&answers)?;
    report_saved(&path, &wired);
    Ok(0)
}

fn report_saved(path: &Path, wired: &[PathBuf]) {
    eprintln!("Saved to {}", path.display());
    for file in wired {
        eprintln!(
            "Wired {}: later sessions load the answers through it",
            file.display()
        );
    }
}

fn recall(args: &[&str]) -> Result<i32, String> {
    let mut query = None;
    let mut json = false;
    for arg in args {
        match *arg {
            "--json" => json = true,
            _ if query.is_none() && !arg.starts_with('-') => query = Some(*arg),
            _ => return Err(format!("unknown argument `{arg}`\n\n{USAGE}")),
        }
    }
    let store = load(&store_path(&project_root()?))?;
    let found: Vec<&Entry> = store
        .entries
        .iter()
        .filter(|entry| query.is_none_or(|query| mentions(entry, query)))
        .collect();
    if json {
        println!("{}", to_json(&found));
    } else if found.is_empty() {
        println!(
            "{}",
            if query.is_some() {
                "No recorded answer matches."
            } else {
                "No answers recorded in this project yet."
            }
        );
    } else {
        let mut out = String::new();
        for (index, entry) in found.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            push_line(&mut out, &entry_text(entry));
        }
        print!("{out}");
    }
    Ok(0)
}

/// An answer to save, with the question it belongs to.
struct Answer<'a> {
    question: &'a str,
    text: String,
    options: &'a [&'a str],
    checked: Option<&'a str>,
    why: Option<&'a str>,
    recommend: Option<&'a str>,
}

/// Save answers. The first answer ever saved in a project also points the project's
/// instruction files at the answers file.
fn save(answers: &[Answer<'_>]) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let root = project_root()?;
    let path = store_path(&root);
    let first = !path.exists();
    let mut store = load(&path)?;
    for answer in answers {
        store.record(answer);
    }
    write_atomic(&path, &render(&store))?;
    let wired = if first {
        wire_project(&root, false)?
    } else {
        Vec::new()
    };
    Ok((path, wired))
}

/// One answered question: its `## ` heading, then its `- Key: value` lines. Lines the
/// tool does not know are kept, so hand edits survive the next write.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    lines: Vec<String>,
}

impl Entry {
    fn new(question: &str) -> Self {
        Self {
            lines: vec![format!("## {question}")],
        }
    }

    fn question(&self) -> &str {
        self.lines[0].strip_prefix("## ").unwrap_or(&self.lines[0])
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.lines[1..].iter().find_map(|line| {
            let (name, value) = field(line.as_str())?;
            (name == key).then_some(value)
        })
    }

    fn set(&mut self, key: &str, value: &str) {
        match self.lines[1..]
            .iter_mut()
            .find(|line| field(line).is_some_and(|(name, _)| name == key))
        {
            Some(line) => *line = format!("- {key}: {value}"),
            None => self.lines.push(format!("- {key}: {value}")),
        }
    }
}

/// Split a `- Key: value` line.
fn field(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.strip_prefix("- ")?.split_once(": ")?;
    Some((key, value))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Store {
    /// Everything before the first question.
    preamble: Vec<String>,
    entries: Vec<Entry>,
}

impl Store {
    fn push(&mut self, question: &str) {
        self.entries.push(Entry::new(question));
    }

    /// Put an answer in: the entry of a recorded question gets the new answer and keeps
    /// the old one as `Previously`; a new question is appended.
    fn record(&mut self, answer: &Answer<'_>) {
        let index = match self
            .entries
            .iter()
            .position(|entry| same_question(entry.question(), answer.question))
        {
            Some(index) => {
                let entry = &mut self.entries[index];
                let (old, asked) = (
                    entry.get("Answer").map(str::to_owned),
                    entry.get("Asked").unwrap_or("?").to_owned(),
                );
                if let Some(old) = old {
                    let old = format!("{old} ({asked})");
                    let history = entry
                        .get("Previously")
                        .map_or_else(|| old.clone(), |previous| format!("{previous}; {old}"));
                    entry.set("Previously", &history);
                }
                entry.lines[0] = format!("## {}", answer.question);
                index
            }
            None => {
                self.push(answer.question);
                self.entries.len() - 1
            }
        };
        let entry = &mut self.entries[index];
        entry.set("Asked", &format!("{} by {}", today(), agent()));
        if !answer.options.is_empty() {
            entry.set("Options", &answer.options.join(" · "));
        }
        if let Some(checked) = answer.checked {
            entry.set("Checked", checked);
        }
        if let Some(why) = answer.why {
            entry.set("Why", why);
        }
        if let Some(recommend) = answer.recommend {
            entry.set("Recommend", recommend);
        }
        entry.set("Answer", &answer.text);
    }
}

fn parse(text: &str) -> Store {
    let mut store = Store::default();
    for line in text.lines() {
        if let Some(question) = line.strip_prefix("## ") {
            store.push(question);
        } else if let Some(entry) = store.entries.last_mut() {
            entry.lines.push(line.to_owned());
        } else {
            store.preamble.push(line.to_owned());
        }
    }
    if trim_end(&store.preamble).is_empty() {
        store.preamble = PREAMBLE.lines().map(str::to_owned).collect();
    }
    store
}

fn load(path: &Path) -> Result<Store, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(parse(&text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(parse("")),
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

fn render(store: &Store) -> String {
    let mut out = String::new();
    for line in trim_end(&store.preamble) {
        push_line(&mut out, line);
    }
    for entry in &store.entries {
        out.push('\n');
        push_line(&mut out, &entry_text(entry));
    }
    out
}

/// An entry as it is shown: its lines without the blank ones that separate entries.
fn entry_text(entry: &Entry) -> String {
    trim_end(&entry.lines).join("\n")
}

fn trim_end(lines: &[String]) -> &[String] {
    let end = lines
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(0, |index| index + 1);
    &lines[..end]
}

fn push_line(out: &mut String, text: &str) {
    out.push_str(text.trim_end());
    out.push('\n');
}

/// Questions match when they differ only in case, whitespace or final punctuation.
fn same_question(a: &str, b: &str) -> bool {
    normalize(a) == normalize(b)
}

fn normalize(question: &str) -> String {
    question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .trim_end_matches(['?', '.', '!'])
        .trim_end()
        .to_owned()
}

fn mentions(entry: &Entry, query: &str) -> bool {
    let query = query.to_lowercase();
    entry
        .lines
        .iter()
        .any(|line| line.to_lowercase().contains(&query))
}

fn to_json(entries: &[&Entry]) -> String {
    let mut out = String::from("[");
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"question\":");
        quote(&mut out, entry.question());
        for (name, key) in [
            ("Answer", "answer"),
            ("Asked", "asked"),
            ("Checked", "checked"),
            ("Why", "why"),
            ("Recommend", "recommend"),
            ("Options", "options"),
            ("Previously", "previously"),
        ] {
            let Some(value) = entry.get(name) else {
                continue;
            };
            out.push_str(&format!(",\"{key}\":"));
            if key == "options" {
                out.push('[');
                for (index, option) in value.split(" · ").enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    quote(&mut out, option);
                }
                out.push(']');
            } else {
                quote(&mut out, value);
            }
        }
        out.push('}');
    }
    out.push(']');
    out
}

/// Append `text` as a JSON string.
fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{code:04x}", code = u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The project root: the nearest directory with a `.git`, else the working directory.
fn project_root() -> Result<PathBuf, String> {
    let cwd =
        env::current_dir().map_err(|err| format!("cannot find the current directory: {err}"))?;
    let root = cwd
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf);
    Ok(root.unwrap_or(cwd))
}

fn store_path(root: &Path) -> PathBuf {
    root.join(STORE_DIR).join(STORE_FILE)
}

fn home() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| "cannot find the home directory: HOME is not set".to_owned())
}

/// The harness the agent runs in, read from the variables each one sets for shell commands.
fn agent() -> &'static str {
    if env::var_os("PI_SESSION_ID").is_some() || env::var_os("OMPCODE").is_some() {
        "omp"
    } else if env::var_os("CLAUDECODE").is_some() {
        "claude-code"
    } else if env::var_os("CODEX_THREAD_ID").is_some() || env::var_os("CODEX_SANDBOX").is_some() {
        "codex"
    } else {
        "user"
    }
}

/// Today's date in UTC, as `YYYY-MM-DD`.
fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// The civil date of a day count since 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Write through a sibling temporary file, so a crash never leaves a half-written file.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let directory = path.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(directory)
        .map_err(|err| format!("cannot create {}: {err}", directory.display()))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.tmp"));
    let written = fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, path));
    if let Err(err) = written {
        let _ = fs::remove_file(&temporary);
        return Err(format!("cannot write {}: {err}", path.display()));
    }
    Ok(())
}

/// Replace the block between the markers with `block`, or remove it. Returns the new
/// text only when it differs from `text`.
fn set_block(text: &str, block: &str, remove: bool) -> Option<String> {
    #[derive(PartialEq)]
    enum Position {
        Before,
        Skipping,
        After,
    }
    let mut out = String::new();
    let mut position = Position::Before;
    for line in text.lines() {
        match line.trim() {
            MARKER if position == Position::Before => {
                if !remove {
                    out.push_str(block);
                    out.push('\n');
                }
                position = Position::Skipping;
            }
            MARKER_END if position == Position::Skipping => position = Position::After,
            _ if position == Position::Skipping => {}
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    if position == Position::Before && !remove {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(block);
        out.push('\n');
    }
    if remove && out.ends_with("\n\n") {
        out.pop();
    }
    (out != text).then_some(out)
}

/// Point the project's instruction files at the answers file. Every file that exists is
/// wired; `create` makes one when there is none.
fn wire_project(root: &Path, create: bool) -> Result<Vec<PathBuf>, String> {
    let mut changed = Vec::new();
    let mut present = false;
    for name in ["AGENTS.md", "CLAUDE.md"] {
        let path = root.join(name);
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        present = true;
        if let Some(text) = set_block(&text, PROJECT_BLOCK, false) {
            write_atomic(&path, &text)?;
            changed.push(path);
        }
    }
    if !present && create {
        let path = root.join("AGENTS.md");
        write_atomic(&path, &format!("{PROJECT_BLOCK}\n"))?;
        changed.push(path);
    }
    Ok(changed)
}

/// Install or remove, in the home directory: the skill every agent shares, its link for
/// Claude Code, and the instruction block of each harness that is installed.
fn wire_global(remove: bool) -> Result<Vec<String>, String> {
    let home = home()?;
    let mut report = Vec::new();
    let skill = home.join(".agents/skills").join(SKILL_NAME);
    let link = home.join(".claude/skills").join(SKILL_NAME);
    if remove {
        for path in [&skill, &link] {
            if path.symlink_metadata().is_ok() {
                remove_any(path)?;
                report.push(format!("removed {}", path.display()));
            }
        }
    } else {
        fs::create_dir_all(&skill)
            .map_err(|err| format!("cannot create {}: {err}", skill.display()))?;
        let text = skill_text();
        let file = skill.join("SKILL.md");
        if fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
            write_atomic(&file, &text)?;
        }
        report.push(format!("skill: {}", file.display()));
        report.extend(link_claude_skill(&home, &skill, &link)?);
    }
    let harnesses: [(&str, &str, Harness); 3] = [
        (".omp/agent", "AGENTS.md", Harness::Omp),
        (".claude", "CLAUDE.md", Harness::Claude),
        (".codex", "AGENTS.md", Harness::Codex),
    ];
    for (directory, name, harness) in harnesses {
        let directory = home.join(directory);
        if !directory.is_dir() {
            continue;
        }
        let path = directory.join(name);
        let text = fs::read_to_string(&path).unwrap_or_default();
        let had_block = text.contains(MARKER);
        if let Some(text) = set_block(&text, &global_block(harness), remove) {
            if remove && text.trim().is_empty() {
                fs::remove_file(&path)
                    .map_err(|err| format!("cannot remove {}: {err}", path.display()))?;
            } else {
                write_atomic(&path, &text)?;
            }
            let action = match (remove, had_block) {
                (true, _) => "removed from",
                (false, true) => "updated in",
                (false, false) => "added to",
            };
            report.push(format!("instructions {action} {}", path.display()));
        }
    }
    Ok(report)
}

/// Claude Code reads only `~/.claude/skills`, so it gets a link to the shared copy.
fn link_claude_skill(home: &Path, skill: &Path, link: &Path) -> Result<Option<String>, String> {
    if !home.join(".claude/skills").is_dir() {
        return Ok(None);
    }
    match fs::symlink_metadata(link) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("cannot inspect {}: {err}", link.display())),
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = fs::canonicalize(link).ok();
            if target != fs::canonicalize(skill).ok() {
                return Err(format!(
                    "{} already links to another skill; remove it first",
                    link.display()
                ));
            }
            fs::remove_file(link)
                .map_err(|err| format!("cannot replace {}: {err}", link.display()))?;
        }
        Ok(meta) if ours(link, &meta) => remove_any(link)?,
        Ok(_) => {
            return Err(format!(
                "{} exists and was not written by {SKILL_NAME}; remove it first",
                link.display()
            ));
        }
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("../../.agents/skills/agent-ask", link)
        .map_err(|err| format!("cannot link {}: {err}", link.display()))?;
    #[cfg(not(unix))]
    copy_dir(skill, link)?;
    Ok(Some(format!("linked {}", link.display())))
}

/// Whether a path was written by this tool: a directory holding our skill, or our text.
fn ours(path: &Path, meta: &fs::Metadata) -> bool {
    let text = if meta.is_dir() {
        fs::read_to_string(path.join("SKILL.md"))
    } else {
        fs::read_to_string(path)
    };
    text.unwrap_or_default().contains(MARKER)
}

fn remove_any(path: &Path) -> Result<(), String> {
    let result = if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|err| format!("cannot remove {}: {err}", path.display()))
}

#[cfg(not(unix))]
fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|err| format!("cannot create {}: {err}", to.display()))?;
    for entry in
        fs::read_dir(from).map_err(|err| format!("cannot read {}: {err}", from.display()))?
    {
        let entry = entry.map_err(|err| format!("cannot read {}: {err}", from.display()))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if entry
            .file_type()
            .map_err(|err| format!("cannot read {}: {err}", from.display()))?
            .is_dir()
        {
            copy_dir(&source, &target)?;
        } else {
            fs::copy(&source, &target)
                .map_err(|err| format!("cannot copy {}: {err}", source.display()))?;
        }
    }
    Ok(())
}

/// The directory `install --to DIR` named; the default is `~/.local/bin`.
fn binary_dir(args: &[&str], command: &str) -> Result<PathBuf, String> {
    match args {
        [] => Ok(home()?.join(".local/bin")),
        ["--to", directory] => Ok(PathBuf::from(directory)),
        _ => Err(format!("{command} takes only `--to DIR`\n\n{USAGE}")),
    }
}

fn install(args: &[&str]) -> Result<i32, String> {
    let directory = binary_dir(args, "install")?;
    let executable =
        env::current_exe().map_err(|err| format!("cannot find this executable: {err}"))?;
    let target = directory.join(SKILL_NAME);
    fs::create_dir_all(&directory)
        .map_err(|err| format!("cannot create {}: {err}", directory.display()))?;
    let same =
        target.exists() && fs::canonicalize(&target).ok() == fs::canonicalize(&executable).ok();
    if !same {
        fs::copy(&executable, &target)
            .map_err(|err| format!("cannot copy to {}: {err}", target.display()))?;
    }
    println!("binary: {}", target.display());
    let on_path = env::var_os("PATH").is_some_and(|path| {
        env::split_paths(&path)
            .any(|dir| fs::canonicalize(&dir).ok() == fs::canonicalize(&directory).ok())
    });
    if !on_path {
        println!("note: {} is not on PATH", directory.display());
    }
    for line in wire_global(false)? {
        println!("{line}");
    }
    Ok(0)
}

fn uninstall(args: &[&str]) -> Result<i32, String> {
    for line in wire_global(true)? {
        println!("{line}");
    }
    let target = binary_dir(args, "uninstall")?.join(SKILL_NAME);
    if target.is_file() {
        remove_any(&target)?;
        println!("removed {}", target.display());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUESTION: &str = "## Which database?\n- Asked: 2026-11-30 by omp\n- Options: Postgres · SQLite\n- Answer: Postgres\n";

    #[test]
    fn a_round_trip_keeps_the_file() {
        let text = format!("{PREAMBLE}\n\n{QUESTION}\n## Tabs or spaces?\n- Answer: Tabs\n");
        assert_eq!(
            render(&parse(&text)),
            text,
            "the file is stable under a rewrite"
        );
    }

    #[test]
    fn an_empty_or_missing_file_gets_the_preamble() {
        assert_eq!(render(&parse("")), format!("{PREAMBLE}\n"));
        assert_eq!(
            parse("\n\n").preamble,
            PREAMBLE.lines().map(str::to_owned).collect::<Vec<_>>()
        );
    }

    #[test]
    fn fields_are_found_set_and_added_in_order() {
        let mut entry = parse(&format!("{PREAMBLE}\n\n{QUESTION}"))
            .entries
            .remove(0);
        assert_eq!(entry.question(), "Which database?");
        assert_eq!(entry.get("Answer"), Some("Postgres"));
        assert_eq!(entry.get("Missing"), None);
        entry.set("Answer", "SQLite");
        entry.set("Why", "ops knows it");
        assert_eq!(
            entry.lines,
            [
                "## Which database?",
                "- Asked: 2026-11-30 by omp",
                "- Options: Postgres · SQLite",
                "- Answer: SQLite",
                "- Why: ops knows it",
            ]
        );
    }

    #[test]
    fn questions_match_ignoring_case_space_and_punctuation() {
        assert!(same_question("Which database?", "which   DATABASE ?"));
        assert!(same_question("Tabs or spaces.", "tabs or spaces"));
        assert!(!same_question("Which database?", "Which cache?"));
    }

    #[test]
    fn the_block_is_added_replaced_and_removed() {
        let block = format!("{MARKER}\nhello\n{MARKER_END}");
        let text = "# Notes\n";
        let added = set_block(text, &block, false).expect("first call changes the file");
        assert_eq!(added, format!("# Notes\n\n{block}\n"));
        assert_eq!(
            set_block(&added, &block, false),
            None,
            "second call changes nothing"
        );
        let other = format!("{MARKER}\nnew\n{MARKER_END}");
        assert_eq!(
            set_block(&added, &other, false),
            Some(format!("# Notes\n\n{other}\n"))
        );
        assert_eq!(set_block(&added, &block, true), Some(text.to_owned()));
        assert_eq!(set_block(text, &block, true), None, "nothing to remove");
    }

    #[test]
    fn json_escapes_what_json_needs() {
        let entry = parse(&format!("{PREAMBLE}\n\n{QUESTION}\n- Why: say \"hi\"\\\n"))
            .entries
            .remove(0);
        assert_eq!(
            to_json(&[&entry]),
            r#"[{"question":"Which database?","answer":"Postgres","asked":"2026-11-30 by omp","why":"say \"hi\"\\","options":["Postgres","SQLite"]}]"#
        );
    }

    #[test]
    fn every_harness_gets_its_own_way_to_ask() {
        assert!(global_block(Harness::Omp).contains("pty: true"));
        assert!(global_block(Harness::Claude).contains("`AskUserQuestion`"));
        assert!(global_block(Harness::Codex).contains("`request_user_input`"));
        assert!(skill_text().contains("name: agent-ask\ndescription: "));
        for text in [global_block(Harness::Omp), skill_text()] {
            assert!(
                !text.contains("{HOW}") && !text.contains("{FALLBACK}"),
                "placeholders filled"
            );
        }
    }

    #[test]
    fn dates_come_out_right_at_the_edges() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
        assert_eq!(civil_from_days(20_787), (2026, 11, 30));
        assert!(
            today().len() == 10 && today().as_str() >= "2026-11-30",
            "{}",
            today()
        );
    }

    /// A question that carries proper reasoning; `recommend` is its first option.
    fn reasoned<'a>(text: &'a str, options: &[&'a str], answer: Option<&'a str>) -> Question<'a> {
        Question {
            text,
            options: options.to_vec(),
            checked: Some("looked at the code and the docs"),
            why: Some("it changes migrations and hosting"),
            recommend: options.first().copied().or(Some("billing-api")),
            answer,
        }
    }

    #[test]
    fn the_short_form_builds_one_question() {
        let parsed = parse_questions(
            &[
                "Q?",
                "A",
                "B",
                "--checked",
                "c",
                "--why",
                "because",
                "--recommend",
                "B",
            ],
            Kind::Ask,
        )
        .expect("valid");
        assert_eq!(
            parsed,
            [Question {
                text: "Q?",
                options: vec!["A", "B"],
                checked: Some("c"),
                why: Some("because"),
                recommend: Some("B"),
                answer: None,
            }]
        );
        let parsed = parse_questions(
            &["Q?", "Typed", "-o", "A", "-o", "B", "-c", "c", "-r", "A"],
            Kind::Record,
        )
        .expect("valid");
        assert_eq!(
            parsed,
            [Question {
                text: "Q?",
                options: vec!["A", "B"],
                checked: Some("c"),
                why: None,
                recommend: Some("A"),
                answer: Some("Typed"),
            }]
        );
        let parsed = parse_questions(&["--", "-x"], Kind::Ask).expect("valid");
        assert_eq!(parsed, [Question::new("-x")]);
    }

    #[test]
    fn the_long_form_builds_several_questions() {
        let parsed = parse_questions(
            &[
                "--question",
                "Q1?",
                "-o",
                "A",
                "--option=B",
                "--why",
                "w",
                "--answer",
                "Picked",
                "--question=Q2?",
                "--answer",
                "Typed",
                "--recommend",
                "Typed",
            ],
            Kind::Record,
        )
        .expect("valid");
        assert_eq!(
            parsed,
            [
                Question {
                    text: "Q1?",
                    options: vec!["A", "B"],
                    checked: None,
                    why: Some("w"),
                    recommend: None,
                    answer: Some("Picked"),
                },
                Question {
                    text: "Q2?",
                    options: vec![],
                    checked: None,
                    why: None,
                    recommend: Some("Typed"),
                    answer: Some("Typed"),
                },
            ]
        );
    }

    #[test]
    fn incomplete_or_mixed_calls_are_refused() {
        for (args, kind) in [
            (&["--why"][..], Kind::Ask),
            (&["--answer", "x"], Kind::Ask),
            (&["Q?", "A", "--question", "Q2?"], Kind::Ask),
            (&["Q?", "A", "extra"], Kind::Record),
            (&["--option", "A"], Kind::Ask),
        ] {
            assert!(parse_questions(args, kind).is_err(), "{args:?}");
        }
        let missing = [reasoned("Q?", &["A"], None)];
        assert!(
            check(&missing, Kind::Record).is_err(),
            "a recorded question needs an answer"
        );
        check(&missing, Kind::Ask).expect("asking needs no answer");
        let twice = [
            reasoned("Which?", &[], Some("a")),
            reasoned("which ?", &[], Some("b")),
        ];
        assert!(
            check(&twice, Kind::Record).is_err(),
            "the same question twice"
        );
        let blank = [reasoned("  ", &[], Some("a"))];
        assert!(check(&blank, Kind::Record).is_err(), "a blank question");
    }

    #[test]
    fn a_question_without_proper_reasoning_is_refused() {
        check(
            &[reasoned("Which db?", &["A", "B"], Some("A"))],
            Kind::Record,
        )
        .expect("a reasoned question passes");

        let mut thin_checked = reasoned("Which db?", &["A", "B"], Some("A"));
        thin_checked.checked = Some("n/a");
        assert!(
            check(&[thin_checked], Kind::Record).is_err(),
            "a reason needs a sentence"
        );

        let mut no_why = reasoned("Which db?", &["A"], Some("A"));
        no_why.why = None;
        assert!(
            check(&[no_why], Kind::Record).is_err(),
            "what the choice changes is required"
        );

        let mut no_recommendation = reasoned("Which db?", &["A"], Some("A"));
        no_recommendation.recommend = None;
        assert!(
            check(&[no_recommendation], Kind::Record).is_err(),
            "the agent's own answer is required"
        );

        let mut elsewhere = reasoned("Which db?", &["A", "B"], Some("A"));
        elsewhere.recommend = Some("MySQL");
        assert!(
            check(&[elsewhere], Kind::Record).is_err(),
            "the recommendation is one of the options"
        );

        let text = Question {
            text: "Name?",
            options: vec![],
            checked: Some("nothing names it yet"),
            why: Some("sets the repo and the image name"),
            recommend: Some("billing-api"),
            answer: Some("billing-api"),
        };
        check(&[text], Kind::Record).expect("a text box starts with any recommendation");
    }
}
