//! `ask` in a real pseudo-terminal, the way omp runs it with `pty: true`.
#![cfg(target_os = "linux")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

/// The pause before each burst of keys, which gives `ask` time to put its prompt up.
const PROMPT_READY: Duration = Duration::from_millis(700);

fn sandbox(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-ask-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create the sandbox");
    dir
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Run `ask` under `script`, which gives it a pseudo-terminal. Each burst of keys goes in
/// one `PROMPT_READY` after the last; stdout is led to `answer_file` so it holds the
/// answers and nothing else. Returns the exit code and what the terminal showed.
fn ask_with_keys(dir: &Path, answer_file: &Path, args: &[&str], keys: &[&[u8]]) -> (i32, String) {
    let command = format!(
        "{} ask {} > {}",
        quoted(env!("CARGO_BIN_EXE_agent-ask")),
        args.iter()
            .map(|arg| quoted(arg))
            .collect::<Vec<_>>()
            .join(" "),
        quoted(&answer_file.to_string_lossy())
    );
    let mut script = Command::new("script")
        .args(["-q", "-e", "-c", &command, "/dev/null"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn script");
    let mut stdin = script.stdin.take().expect("script's stdin");
    let keys: Vec<Vec<u8>> = keys.iter().map(|burst| burst.to_vec()).collect();
    let typing = thread::spawn(move || {
        for burst in keys {
            thread::sleep(PROMPT_READY);
            let _ = stdin.write_all(&burst);
            let _ = stdin.flush();
        }
        // Hold the terminal open until the answers are written; EOF would hang up on `ask`.
        thread::sleep(PROMPT_READY);
    });
    let output = script.wait_with_output().expect("script exits");
    typing.join().expect("the typing thread ends");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn the_user_sees_the_reasoning_and_can_pick_another_option() {
    let dir = sandbox("pty-pick");
    let answer = dir.join("answer.txt");
    let (code, shown) = ask_with_keys(
        &dir,
        &answer,
        &[
            "Which database?",
            "Postgres",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "ops runs no new stateful service",
            "--recommend",
            "Postgres",
        ],
        &[b"\x1b[B\r"],
    );
    assert_eq!(code, 0, "{shown}");
    assert_eq!(fs::read_to_string(&answer).expect("the answer"), "SQLite\n");
    assert!(shown.contains("Checked: no db in Cargo.toml"), "{shown}");
    assert!(
        shown.contains("Why it matters: ops runs no new stateful service"),
        "{shown}"
    );
    assert!(shown.contains("Postgres (recommended)"), "{shown}");
    assert!(shown.contains("Send back: check more first"), "{shown}");
    let stored = fs::read_to_string(dir.join(".agent-ask/answers.md")).expect("the store");
    assert!(
        stored.contains(
            "- Checked: no db in Cargo.toml\n\
             - Why: ops runs no new stateful service\n\
             - Recommend: Postgres\n\
             - Answer: SQLite\n"
        ),
        "{stored}"
    );
}

#[test]
fn enter_accepts_the_recommendation_wherever_it_stands() {
    let dir = sandbox("pty-recommend");
    let answer = dir.join("answer.txt");
    let (code, _) = ask_with_keys(
        &dir,
        &answer,
        &[
            "Which database?",
            "Postgres",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "ops runs no new stateful service",
            "--recommend",
            "SQLite",
        ],
        &[b"\r"],
    );
    assert_eq!(code, 0);
    assert_eq!(fs::read_to_string(&answer).expect("the answer"), "SQLite\n");
}

#[test]
fn several_questions_are_answered_one_after_the_other() {
    let dir = sandbox("pty-many");
    let answer = dir.join("answer.txt");
    let (code, shown) = ask_with_keys(
        &dir,
        &answer,
        &[
            "--question",
            "Which database?",
            "--option",
            "Postgres",
            "--option",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "ops runs no new stateful service",
            "--recommend",
            "Postgres",
            "--question",
            "Migrate now?",
            "--option",
            "Yes, migrate",
            "--checked",
            "the old db still serves traffic",
            "--why",
            "a migration during the day stalls checkout",
            "--recommend",
            "Yes, migrate",
            "--question",
            "Service name?",
            "--checked",
            "nothing names it yet",
            "--why",
            "sets the repo and the image name",
            "--recommend",
            "billing-api",
        ],
        &[b"\x1b[B\r", b"\r", b"\r"],
    );
    assert_eq!(code, 0, "{shown}");
    // The third answer is the recommendation of a text box, accepted as it is.
    assert_eq!(
        fs::read_to_string(&answer).expect("the answers"),
        "SQLite\nYes, migrate\nbilling-api\n"
    );
    assert!(shown.contains("(1/3) Which database?"), "{shown}");
    assert!(shown.contains("(3/3) Service name?"), "{shown}");
    let stored = fs::read_to_string(dir.join(".agent-ask/answers.md")).expect("the store");
    assert!(stored.contains("- Answer: SQLite\n"), "{stored}");
    assert!(stored.contains("- Answer: Yes, migrate\n"), "{stored}");
    assert!(stored.contains("## Service name?\n- Asked: "), "{stored}");
    assert!(stored.ends_with("- Answer: billing-api\n"), "{stored}");
}

#[test]
fn cancelling_saves_nothing_and_exits_4() {
    let dir = sandbox("pty-cancel");
    let answer = dir.join("answer.txt");
    let (code, _) = ask_with_keys(
        &dir,
        &answer,
        &[
            "Which database?",
            "Postgres",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "ops runs no new stateful service",
            "--recommend",
            "Postgres",
        ],
        &[b"\x03"],
    );
    assert_eq!(code, 4);
    let printed = fs::read_to_string(&answer).expect("the redirect created the file");
    assert!(printed.is_empty(), "no answer is printed: {printed:?}");
    assert!(!dir.join(".agent-ask").exists(), "nothing is saved");
}

#[test]
fn cancelling_a_later_question_saves_nothing_at_all() {
    let dir = sandbox("pty-cancel-later");
    let answer = dir.join("answer.txt");
    let (code, _) = ask_with_keys(
        &dir,
        &answer,
        &[
            "--question",
            "First?",
            "--option",
            "A",
            "--checked",
            "nothing in the repo settles it",
            "--why",
            "it changes migrations and hosting",
            "--recommend",
            "A",
            "--question",
            "Second?",
            "--option",
            "B",
            "--checked",
            "nothing in the repo settles it",
            "--why",
            "it changes migrations and hosting",
            "--recommend",
            "B",
        ],
        &[b"\r", b"\x03"],
    );
    assert_eq!(code, 4);
    assert!(
        !dir.join(".agent-ask").exists(),
        "nothing is saved, not even the answered question"
    );
}

#[test]
fn sending_back_exits_5_with_the_users_note() {
    let dir = sandbox("pty-send-back");
    let answer = dir.join("answer.txt");
    // Down three times, from the recommendation to "Send back"; then the note.
    let (code, _) = ask_with_keys(
        &dir,
        &answer,
        &[
            "Which database?",
            "Postgres",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "ops runs no new stateful service",
            "--recommend",
            "Postgres",
        ],
        &[
            b"\x1b[B\x1b[B\x1b[B\r",
            b"You did not check the migrations",
            b"\r",
        ],
    );
    assert_eq!(code, 5);
    assert_eq!(
        fs::read_to_string(&answer).expect("stdout holds the note"),
        "You did not check the migrations\n"
    );
    assert!(!dir.join(".agent-ask").exists(), "nothing is saved");
}
