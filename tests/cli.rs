//! Runs the binary the way an agent does: through its command line and its files.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A fresh directory per test; nothing touches the test's own working directory.
fn sandbox(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-ask-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create the sandbox");
    dir
}

/// Run `agent-ask` in `dir` with `home` as HOME. Its streams are pipes, never a terminal,
/// and the variables the surrounding agent harness sets are dropped.
fn run_in(dir: &Path, home: Option<&Path>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-ask"));
    command
        .current_dir(dir)
        .args(args)
        .env_remove("PI_SESSION_ID")
        .env_remove("OMPCODE")
        .env_remove("CLAUDECODE")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SANDBOX");
    if let Some(home) = home {
        command.env("HOME", home);
    }
    command.output().expect("run agent-ask")
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("read the file")
}

/// The `- Asked:` line of a stored answer, without its key.
fn asked(text: &str) -> &str {
    text.lines()
        .find_map(|line| line.strip_prefix("- Asked: "))
        .expect("an Asked line")
}

/// Run a call built as owned strings.
fn run_vec(dir: &Path, home: Option<&Path>, args: &[String]) -> Output {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run_in(dir, home, &args)
}

/// A well-formed `record` call: the reasoning every question must carry.
fn record(question: &str, answer: &str, options: &[&str], recommend: &str) -> Vec<String> {
    let mut args = vec!["record".into(), question.into(), answer.into()];
    for option in options {
        args.extend(["-o".into(), (*option).into()]);
    }
    args.extend(
        [
            "--checked",
            "nothing in the repo settles it",
            "--why",
            "it changes migrations and hosting",
            "--recommend",
            recommend,
        ]
        .map(str::to_owned),
    );
    args
}

#[test]
fn a_recorded_answer_is_recalled_as_text_and_json() {
    let dir = sandbox("record");
    fs::write(dir.join("AGENTS.md"), "# Notes\n").expect("write AGENTS.md");
    let out = run_in(
        &dir,
        None,
        &[
            "record",
            "Which database?",
            "Postgres",
            "-o",
            "Postgres",
            "-o",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "ops runs no new stateful service",
            "--recommend",
            "Postgres",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let file = dir.join(".agent-ask/answers.md");
    let text = read(&file);
    assert!(
        text.starts_with("<!-- agent-ask v1 -->\n# Answered questions\n"),
        "{text}"
    );
    assert!(
        text.contains(
            "## Which database?\n\
             - Asked: "
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "- Options: Postgres · SQLite\n\
             - Checked: no db in Cargo.toml\n\
             - Why: ops runs no new stateful service\n\
             - Recommend: Postgres\n\
             - Answer: Postgres\n"
        ),
        "{text}"
    );
    // The first answer also points the project's AGENTS.md at the file.
    let agents = read(&dir.join("AGENTS.md"));
    assert!(agents.contains("@.agent-ask/answers.md"), "{agents}");

    let out = run_in(&dir, None, &["recall"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let recalled = stdout(&out);
    assert!(recalled.starts_with("## Which database?\n"), "{recalled}");
    assert!(recalled.ends_with("- Answer: Postgres\n"), "{recalled}");
    assert!(
        recalled.contains("- Checked: no db in Cargo.toml\n"),
        "the reasoning travels with the answer: {recalled}"
    );
    assert!(
        !recalled.contains("# Answered questions"),
        "the preamble stays in the file: {recalled}"
    );

    let out = run_in(&dir, None, &["recall", "--json"]);
    assert_eq!(
        stdout(&out),
        format!(
            "[{{\"question\":\"Which database?\",\"answer\":\"Postgres\",\"asked\":\"{}\",\
             \"checked\":\"no db in Cargo.toml\",\"why\":\"ops runs no new stateful service\",\
             \"recommend\":\"Postgres\",\"options\":[\"Postgres\",\"SQLite\"]}}]\n",
            asked(&text)
        )
    );

    let out = run_in(&dir, None, &["recall", "mysql"]);
    assert_eq!(stdout(&out), "No recorded answer matches.\n");
    let out = run_in(&dir, None, &["recall", "SQLITE"]);
    assert!(stdout(&out).contains("## Which database?"));
}

#[test]
fn asking_again_replaces_the_answer_and_keeps_the_old_one() {
    let dir = sandbox("supersede");
    run_vec(
        &dir,
        None,
        &record("Which database?", "SQLite", &[], "SQLite"),
    );
    run_vec(
        &dir,
        None,
        &record("which   DATABASE ?", "Postgres", &[], "Postgres"),
    );
    let text = read(&dir.join(".agent-ask/answers.md"));
    assert_eq!(text.matches("## ").count(), 1, "{text}");
    assert!(text.contains("## which   DATABASE ?\n"), "{text}");
    assert!(
        text.contains(&format!(
            "- Answer: Postgres\n- Previously: SQLite ({})\n",
            asked(&text)
        )),
        "{text}"
    );
}

#[test]
fn answers_belong_to_the_project_not_to_the_directory() {
    let dir = sandbox("root");
    fs::create_dir(dir.join(".git")).expect("fake a repository");
    let sub = dir.join("a/b");
    fs::create_dir_all(&sub).expect("create a subdirectory");
    run_vec(&sub, None, &record("Tabs or spaces?", "Tabs", &[], "Tabs"));
    assert!(dir.join(".agent-ask/answers.md").is_file());
    assert!(!sub.join(".agent-ask").exists());

    let other = sandbox("elsewhere");
    let out = run_in(&other, None, &["recall"]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "No answers recorded in this project yet.\n");
}

#[test]
fn hand_edits_survive_the_next_write() {
    let dir = sandbox("hand");
    let file = dir.join(".agent-ask/answers.md");
    fs::create_dir_all(file.parent().expect("a parent")).expect("create the store");
    fs::write(
        &file,
        "# My notes\n\n## Which editor?\n- Answer: Vim\n- Note: do not ask again\n",
    )
    .expect("write a hand-made store");
    run_vec(&dir, None, &record("Which shell?", "fish", &[], "fish"));
    let text = read(&file);
    assert!(text.starts_with("# My notes\n"), "{text}");
    assert!(
        text.contains("- Answer: Vim\n- Note: do not ask again\n"),
        "{text}"
    );
    assert!(text.contains("## Which shell?\n- Asked: "), "{text}");
}

#[test]
fn init_wires_the_instruction_files_that_exist_and_creates_one_otherwise() {
    let dir = sandbox("init");
    fs::write(dir.join("AGENTS.md"), "# Notes\n").expect("write AGENTS.md");
    fs::write(dir.join("CLAUDE.md"), "# Claude notes\n").expect("write CLAUDE.md");
    let out = run_in(&dir, None, &["init"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    for (name, notes) in [("AGENTS.md", "# Notes"), ("CLAUDE.md", "# Claude notes")] {
        let text = read(&dir.join(name));
        assert!(text.starts_with(notes), "{text}");
        assert_eq!(text.matches("<!-- agent-ask v1 -->").count(), 1, "{text}");
        assert!(text.contains("@.agent-ask/answers.md"), "{text}");
    }
    let out = run_in(&dir, None, &["init"]);
    assert_eq!(stdout(&out), "Already wired.\n");

    let bare = sandbox("bare");
    let out = run_in(&bare, None, &["init"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(read(&bare.join("AGENTS.md")).contains("@.agent-ask/answers.md"));
}

#[test]
fn install_wires_the_harnesses_and_uninstall_puts_them_back() {
    let dir = sandbox("install");
    let home = dir.join("home");
    for (path, text) in [
        (".omp/agent/AGENTS.md", "omp notes\n"),
        (".claude/CLAUDE.md", "claude notes\n"),
        (".claude/skills/other/SKILL.md", "someone else's skill\n"),
    ] {
        let path = home.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("create a harness directory");
        fs::write(&path, text).expect("write a harness file");
    }
    fs::create_dir_all(home.join(".codex")).expect("create the Codex directory");
    let binary = home.join("bin");
    let install = ["install", "--to", binary.to_str().expect("a UTF-8 path")];

    let out = run_in(&dir, Some(&home), &install);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(binary.join("agent-ask").is_file(), "{}", stdout(&out));

    let skill = home.join(".agents/skills/agent-ask/SKILL.md");
    let link = home.join(".claude/skills/agent-ask");
    assert!(
        read(&skill).starts_with("---\nname: agent-ask\ndescription: "),
        "{}",
        read(&skill)
    );
    assert_eq!(
        fs::read_link(&link).expect("the link"),
        Path::new("../../.agents/skills/agent-ask")
    );
    assert_eq!(
        fs::canonicalize(&link).expect("the link resolves"),
        fs::canonicalize(skill.parent().expect("the skill directory"))
            .expect("the skill directory resolves")
    );

    let omp = read(&home.join(".omp/agent/AGENTS.md"));
    assert!(
        omp.starts_with("omp notes\n\n<!-- agent-ask v1 -->\n"),
        "{omp}"
    );
    assert!(omp.contains("pty: true"), "{omp}");
    assert!(
        read(&home.join(".claude/CLAUDE.md")).contains("`AskUserQuestion`"),
        "Claude Code asks with its own tool"
    );
    assert!(
        read(&home.join(".codex/AGENTS.md")).contains("`request_user_input`"),
        "Codex asks with its own tool"
    );

    // Installing again changes nothing.
    let files = [
        home.join(".omp/agent/AGENTS.md"),
        home.join(".claude/CLAUDE.md"),
        home.join(".codex/AGENTS.md"),
        skill.clone(),
    ];
    let before: Vec<String> = files.iter().map(|file| read(file)).collect();
    let out = run_in(&dir, Some(&home), &install);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let after: Vec<String> = files.iter().map(|file| read(file)).collect();
    assert_eq!(after, before);

    let out = run_in(
        &dir,
        Some(&home),
        &["uninstall", "--to", binary.to_str().expect("a UTF-8 path")],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(read(&home.join(".omp/agent/AGENTS.md")), "omp notes\n");
    assert_eq!(read(&home.join(".claude/CLAUDE.md")), "claude notes\n");
    assert!(
        !home.join(".codex/AGENTS.md").exists(),
        "a file we created goes"
    );
    assert!(!home.join(".agents/skills/agent-ask").exists());
    assert!(fs::symlink_metadata(&link).is_err());
    assert!(!binary.join("agent-ask").exists());
    assert!(home.join(".claude/skills/other/SKILL.md").is_file());
}

#[test]
fn several_questions_record_in_one_call() {
    let dir = sandbox("many");
    let out = run_in(
        &dir,
        None,
        &[
            "record",
            "--question",
            "Which language?",
            "--answer",
            "Rust",
            "-o",
            "Rust",
            "-o",
            "Go",
            "--checked",
            "nothing chooses a language yet",
            "--why",
            "the team knows it well",
            "--recommend",
            "Rust",
            "--question",
            "Service name?",
            "--answer",
            "billing-api",
            "--checked",
            "nothing names the service yet",
            "--why",
            "sets the repo and the image name",
            "--recommend",
            "billing-api",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = read(&dir.join(".agent-ask/answers.md"));
    assert!(text.contains("## Which language?\n- Asked: "), "{text}");
    assert!(
        text.contains(
            "- Options: Rust · Go\n\
             - Checked: nothing chooses a language yet\n\
             - Why: the team knows it well\n\
             - Recommend: Rust\n\
             - Answer: Rust\n"
        ),
        "{text}"
    );
    // A question without options is answered in a text box, so there is nothing to list.
    assert!(text.contains("## Service name?\n- Asked: "), "{text}");
    assert!(text.ends_with("- Answer: billing-api\n"), "{text}");

    let out = run_in(
        &dir,
        None,
        &[
            "record",
            "--question",
            "Which language?",
            "--answer",
            "Go",
            "--checked",
            "nothing chooses a language yet",
            "--why",
            "the team knows it well",
            "--recommend",
            "Go",
            "--question",
            "which  LANGUAGE ?",
            "--answer",
            "Zig",
            "--checked",
            "nothing chooses a language yet",
            "--why",
            "the team knows it well",
            "--recommend",
            "Zig",
        ],
    );
    assert_eq!(code(&out), 1);
    assert!(stderr(&out).contains("appears twice"), "{}", stderr(&out));
    assert!(
        !read(&dir.join(".agent-ask/answers.md")).contains("Zig"),
        "a refused call saves nothing"
    );
}
#[test]
fn bad_arguments_exit_1_with_the_usage() {
    let dir = sandbox("usage");
    for args in [
        &["ask"][..],
        &["ask", "--answer", "typed"],
        &["ask", "Which?", "A", "--question", "Other?"],
        &["record", "Which database?"],
        &["record", "Which database?", "Postgres", "extra"],
        &["recall", "--xml"],
        &["frobnicate"],
        &["record", "Which database?", "  "],
        &["record", "Which database?", "Postgres"],
        &[
            "record",
            "Which database?",
            "Postgres",
            "-o",
            "Postgres",
            "-o",
            "SQLite",
            "--checked",
            "n/a",
            "--why",
            "sets migrations and hosting",
            "--recommend",
            "Postgres",
        ],
        &[
            "record",
            "Which database?",
            "Postgres",
            "-o",
            "Postgres",
            "-o",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "sets migrations and hosting",
            "--recommend",
            "MySQL",
        ],
    ] {
        let out = run_in(&dir, None, args);
        assert_eq!(code(&out), 1, "{args:?}");
        assert!(stderr(&out).contains("USAGE"), "{args:?}: {}", stderr(&out));
    }
    assert_eq!(
        stdout(&run_in(&dir, None, &["--version"])),
        format!("agent-ask {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(stdout(&run_in(&dir, None, &["--help"])).contains("agent-ask ask"));
}

#[test]
fn ask_without_a_terminal_exits_3_and_saves_nothing() {
    let dir = sandbox("no-tty");
    // Two options, one option, none: a question may have any number of options.
    for args in [
        &[
            "ask",
            "Which database?",
            "Postgres",
            "SQLite",
            "--checked",
            "no db in Cargo.toml",
            "--why",
            "sets migrations and hosting",
            "--recommend",
            "Postgres",
        ][..],
        &[
            "ask",
            "Proceed?",
            "Yes",
            "--checked",
            "nothing in the repo settles it",
            "--why",
            "it starts a migration",
            "--recommend",
            "Yes",
        ],
        &[
            "ask",
            "--question",
            "Service name?",
            "--checked",
            "nothing names it yet",
            "--why",
            "sets the repo and the image name",
            "--recommend",
            "billing-api",
        ],
    ] {
        let out = run_in(&dir, None, args);
        assert_eq!(code(&out), 3, "{args:?}: {}", stderr(&out));
        assert!(
            stderr(&out).contains("agent-ask record \"Question?\" \"Answer\""),
            "the way out is named: {}",
            stderr(&out)
        );
        assert!(stdout(&out).is_empty());
    }
    assert!(!dir.join(".agent-ask").exists());
}
