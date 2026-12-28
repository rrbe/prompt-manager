use std::{fs, path::Path};

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

fn pm(data_home: &Path) -> Command {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin!("pm"));
    command
        .env("XDG_DATA_HOME", data_home)
        .env_remove("VISUAL")
        .env_remove("EDITOR");
    command
}

fn write_prompt(directory: &Path, file_name: &str, markdown: &str) -> std::path::PathBuf {
    let path = directory.join(file_name);
    fs::write(&path, markdown).unwrap();
    path
}

#[test]
fn uses_platform_data_directory_when_xdg_is_unset() {
    let directory = TempDir::new().unwrap();
    let mut command = pm(directory.path());
    command.env_remove("XDG_DATA_HOME");
    #[cfg(windows)]
    command
        .env("LOCALAPPDATA", directory.path())
        .env_remove("HOME");
    #[cfg(not(windows))]
    command.env("HOME", directory.path());
    command.args(["list", "--quiet"]).assert().success();

    #[cfg(windows)]
    let expected = directory.path().join("pm/pm.db");
    #[cfg(not(windows))]
    let expected = directory.path().join(".local/share/pm/pm.db");
    assert!(expected.is_file());
}

#[test]
fn xdg_data_directory_overrides_platform_default() {
    let directory = TempDir::new().unwrap();
    let xdg = directory.path().join("xdg");
    let platform = directory.path().join("platform");
    pm(&xdg)
        .env("HOME", &platform)
        .env("LOCALAPPDATA", &platform)
        .args(["list", "--quiet"])
        .assert()
        .success();
    assert!(xdg.join("pm/pm.db").is_file());
    assert!(!platform.exists());
}

fn import_prompt(data_home: &Path, file_name: &str, markdown: &str) {
    let path = write_prompt(data_home, file_name, markdown);
    pm(data_home)
        .args(["import", path.to_str().unwrap()])
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

#[cfg(unix)]
#[test]
fn add_opens_piped_stdin_as_the_initial_prompt_body() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let snapshot = directory.path().join("editor-snapshot.md");
    let editor = directory.path().join("editor.sh");
    fs::write(
        &editor,
        "#!/bin/sh\ncp \"$1\" \"$EDITOR_SNAPSHOT\"\nprintf '%s' 'edited in editor' >> \"$1\"\n",
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    pm(directory.path())
        .env("VISUAL", &editor)
        .env("EDITOR_SNAPSHOT", &snapshot)
        .args(["add", "piped"])
        .write_stdin("first line\nsecond line\n")
        .assert()
        .success()
        .stdout("")
        .stderr("");
    assert!(
        fs::read_to_string(snapshot)
            .unwrap()
            .ends_with("first line\nsecond line\n")
    );

    pm(directory.path())
        .args(["get", "piped"])
        .assert()
        .success()
        .stdout("first line\nsecond line\nedited in editor")
        .stderr("");
}

#[cfg(unix)]
#[test]
fn add_opens_a_redirected_file_as_the_initial_prompt_body() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let body = write_prompt(directory.path(), "body.txt", "redirected body\n");
    let input = fs::File::open(body).unwrap();
    let editor = directory.path().join("editor.sh");
    fs::write(
        &editor,
        "#!/bin/sh\nprintf '%s' 'edited in editor' >> \"$1\"\n",
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();
    let output = std::process::Command::new(assert_cmd::cargo::cargo_bin!("pm"))
        .env("XDG_DATA_HOME", directory.path())
        .env("VISUAL", &editor)
        .env_remove("EDITOR")
        .args(["add", "redirected"])
        .stdin(input)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");

    pm(directory.path())
        .args(["get", "redirected"])
        .assert()
        .success()
        .stdout("redirected body\nedited in editor")
        .stderr("");
}

#[cfg(unix)]
#[test]
fn add_no_edit_saves_stdin_without_opening_the_editor() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let marker = directory.path().join("editor-opened");
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\ntouch \"$EDITOR_MARKER\"\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    pm(directory.path())
        .env("VISUAL", &editor)
        .env("EDITOR_MARKER", &marker)
        .args(["add", "direct", "--no-edit"])
        .write_stdin("direct body\n")
        .assert()
        .success()
        .stdout("")
        .stderr("");
    assert!(!marker.exists());

    pm(directory.path())
        .args(["get", "direct"])
        .assert()
        .success()
        .stdout("direct body\n")
        .stderr("");
}

#[cfg(unix)]
#[test]
fn add_skips_empty_or_whitespace_only_bodies_from_the_editor() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    for body in ["", " \t\n\n"] {
        pm(directory.path())
            .env("VISUAL", &editor)
            .args(["add", "empty"])
            .write_stdin(body)
            .assert()
            .success()
            .stdout("")
            .stderr("\nempty\n  Warning  Prompt was not created: content is empty.\n\n");

        pm(directory.path())
            .args(["get", "empty"])
            .assert()
            .failure()
            .stdout("")
            .stderr(predicate::str::contains("prompt not found: empty"));
    }
}

#[test]
fn add_no_edit_rejects_empty_or_whitespace_only_input() {
    let directory = TempDir::new().unwrap();
    for body in ["", " \t\n\n"] {
        pm(directory.path())
            .env("NO_COLOR", "1")
            .args(["add", "empty", "--no-edit"])
            .write_stdin(body)
            .assert()
            .code(1)
            .stdout("")
            .stderr("Error  prompt content is empty\n");
    }

    pm(directory.path())
        .env_remove("NO_COLOR")
        .env("CLICOLOR_FORCE", "1")
        .args(["add", "empty", "--no-edit"])
        .write_stdin("")
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("\u{1b}[1m\u{1b}[31mError"));

    pm(directory.path())
        .args(["list", "--quiet"])
        .assert()
        .success()
        .stdout("");
}

#[test]
fn add_no_edit_validates_the_prompt_body() {
    let directory = TempDir::new().unwrap();

    pm(directory.path())
        .args(["add", "invalid-template", "--no-edit"])
        .write_stdin("{{ daily report content }}")
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "invalid template syntax at line 1, column 1: invalid expression `{{ daily report content }}`",
        ));
}

#[cfg(unix)]
#[test]
fn add_and_edit_warn_about_single_brace_variables_and_save_content() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let body = "{ project=ezze-server } { image } {{ env=dev }}";
    let warning = "  Warning  Single-brace variable at line 1, column 1\n           Replace: { project=ezze-server }  →  {{ project=ezze-server }}\n  Warning  Single-brace variable at line 1, column 25\n           Replace: { image }  →  {{ image }}\n\n";

    for (name, no_edit) in [("with-editor", false), ("without-editor", true)] {
        let mut command = pm(directory.path());
        command.env("EDITOR", "true").args(["add", name]);
        if no_edit {
            command.arg("--no-edit");
        }
        command
            .write_stdin(body)
            .assert()
            .success()
            .stdout("")
            .stderr(format!("\n{name}\n{warning}"));
        pm(directory.path())
            .args(["export", name])
            .assert()
            .success()
            .stdout(predicate::str::ends_with(body))
            .stderr("");
    }

    let edited_body = "Deploy { image }";
    let edited_document = write_prompt(
        directory.path(),
        "edited.md",
        &format!("---\nname: with-editor\n---\n\n{edited_body}"),
    );
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\ncp \"$EDITED_DOCUMENT\" \"$1\"\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();
    pm(directory.path())
        .env("EDITOR", &editor)
        .env("EDITED_DOCUMENT", &edited_document)
        .args(["edit", "with-editor"])
        .assert()
        .success()
        .stdout("")
        .stderr("\nwith-editor\n  Warning  Single-brace variable at line 1, column 8\n           Replace: { image }  →  {{ image }}\n\n");
    pm(directory.path())
        .args(["export", "with-editor"])
        .assert()
        .success()
        .stdout(predicate::str::ends_with(edited_body))
        .stderr("");
}

#[cfg(unix)]
#[test]
fn add_and_edit_accept_double_brace_variables_and_json_without_warnings() {
    let directory = TempDir::new().unwrap();
    let body = "{{ project=gateway }} {{ image }} {\"outer\": {\"key\": true}}";
    pm(directory.path())
        .args(["add", "valid-braces", "--no-edit"])
        .write_stdin(body)
        .assert()
        .success()
        .stdout("")
        .stderr("");
    pm(directory.path())
        .env("EDITOR", "true")
        .args(["edit", "valid-braces"])
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

#[test]
fn single_brace_warning_uses_the_actual_occurrence_after_a_placeholder() {
    let directory = TempDir::new().unwrap();
    let warning = "Single-brace variable at line 2, column 4";
    pm(directory.path())
        .args(["add", "mixed", "--no-edit"])
        .write_stdin("{{input}}\n中文 {input}")
        .assert()
        .success()
        .stderr(predicate::str::contains(warning));
    pm(directory.path())
        .args(["lint", "mixed"])
        .assert()
        .success()
        .stderr(predicate::str::contains(warning));
}

#[test]
fn renders_piped_input_and_explicit_variables_with_clean_stdout() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "review.md",
        "---\nname: review\n---\n\nLanguage: {{language}}\n\n{{input}}",
    );

    pm(directory.path())
        .args(["get", "review", "-v", "language=rust"])
        .write_stdin("hello\n")
        .assert()
        .success()
        .stdout("Language: rust\n\nhello\n")
        .stderr("");
}

#[test]
fn gets_plain_prompt_without_consuming_piped_input() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "plain.md",
        "---\nname: plain\n---\n\nplain body",
    );

    pm(directory.path())
        .args(["get", "plain"])
        .write_stdin("ignored")
        .assert()
        .success()
        .stdout("plain body")
        .stderr("");
}

#[test]
fn gets_prompt_by_id() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "by-id.md",
        "---\nname: by-id\n---\n\nselected by id",
    );

    pm(directory.path())
        .args(["get", "--id", "1"])
        .assert()
        .success()
        .stdout("selected by id")
        .stderr("");
}

#[test]
fn explicit_input_overrides_piped_input() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "input.md",
        "---\nname: input-test\n---\n\n{{input}}",
    );

    pm(directory.path())
        .args(["get", "input-test", "-v", "input=explicit"])
        .write_stdin("piped")
        .assert()
        .success()
        .stdout("explicit")
        .stderr("");
}

#[test]
fn missing_variables_fail_without_stdout() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "missing.md",
        "---\nname: missing\n---\n\n{{language}}",
    );

    pm(directory.path())
        .args(["get", "missing"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("missing variable: language"));
}

#[test]
fn get_uses_variable_defaults_and_explicit_values_override_them() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "defaults.md",
        "---\nname: defaults\n---\n\n{{language=rust}}/{{language}}/{{query=a=b}}",
    );

    pm(directory.path())
        .args(["get", "defaults"])
        .assert()
        .success()
        .stdout("rust/rust/a=b")
        .stderr("");

    pm(directory.path())
        .args(["get", "defaults", "-v", "language=", "-v", "query=override"])
        .assert()
        .success()
        .stdout("//override")
        .stderr("");
}

#[cfg(unix)]
#[test]
fn exec_renders_stdin_and_variables_and_appends_arguments() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let executable = directory.path().join("capture-exec.sh");
    fs::write(
        &executable,
        "#!/bin/sh\nfor argument in \"$@\"; do printf 'arg=<%s>\\n' \"$argument\"; done\nprintf 'prompt:\\n'\ncat\n",
    )
    .unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    import_prompt(
        directory.path(),
        "executable.md",
        &format!(
            "---\nname: executable\nexec: {} \"configured value\" '$HOME'\n---\n\nLanguage: {{{{language}}}}\n\n{{{{input}}}}",
            executable.display()
        ),
    );

    pm(directory.path())
        .args([
            "exec",
            "executable",
            "-v",
            "language=rust",
            "--",
            "--model",
            "gpt-5.4",
        ])
        .write_stdin("source\n")
        .assert()
        .success()
        .stdout(
            "arg=<configured value>\narg=<$HOME>\narg=<--model>\narg=<gpt-5.4>\nprompt:\nLanguage: rust\n\nsource\n",
        )
        .stderr("");

    pm(directory.path())
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("now"))
        .stderr("");
}

#[cfg(unix)]
#[test]
fn exec_silent_hides_stderr_on_success_and_replays_it_on_failure() {
    let directory = TempDir::new().unwrap();
    let script = directory.path().join("output.sh");
    fs::write(
        &script,
        "printf 'progress\\n' >&2\ncat >/dev/null\nprintf 'answer\\n'\nexit \"$1\"\n",
    )
    .unwrap();
    import_prompt(
        directory.path(),
        "output.md",
        &format!(
            "---\nname: output\nexec: sh '{}'\n---\n\nbody",
            script.display()
        ),
    );

    for (silent, exit_code, expected_stderr) in [
        (false, "0", "progress\n"),
        (true, "0", ""),
        (true, "7", "progress\n"),
    ] {
        let mut command = pm(directory.path());
        command.args(["exec", "output"]);
        if silent {
            command.arg("--silent");
        }
        command
            .args(["--", exit_code])
            .assert()
            .code(exit_code.parse::<i32>().unwrap())
            .stdout("answer\n")
            .stderr(expected_stderr);
    }
}

#[cfg(unix)]
#[test]
fn exec_silent_handles_large_stderr_before_reading_the_prompt() {
    let directory = TempDir::new().unwrap();
    let script = directory.path().join("large-output.sh");
    fs::write(
        &script,
        "dd if=/dev/zero bs=1024 count=1024 >&2 2>/dev/null\ncat >/dev/null\nprintf 'answer\\n'\n",
    )
    .unwrap();
    import_prompt(
        directory.path(),
        "large-output.md",
        &format!(
            "---\nname: large-output\nexec: sh '{}'\n---\n\n{}",
            script.display(),
            "x".repeat(1024 * 1024)
        ),
    );

    pm(directory.path())
        .args(["exec", "large-output", "--silent"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stdout("answer\n")
        .stderr("");
}

#[cfg(unix)]
#[test]
fn exec_supports_id_and_propagates_the_command_exit_code() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let executable = directory.path().join("failing-exec.sh");
    fs::write(&executable, "#!/bin/sh\ncat >/dev/null\nexit 7\n").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    import_prompt(
        directory.path(),
        "failing.md",
        &format!(
            "---\nname: failing\nexec: {}\n---\n\nprompt body",
            executable.display()
        ),
    );

    pm(directory.path())
        .args(["exec", "--id", "1"])
        .assert()
        .failure()
        .code(7)
        .stdout("")
        .stderr("");

    pm(directory.path())
        .args(["list", "--sort", "used"])
        .assert()
        .success()
        .stdout(predicate::str::contains("now"))
        .stderr("");
}

#[test]
fn exec_requires_a_configured_command_and_reports_start_failures() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "plain-exec.md",
        "---\nname: plain-exec\n---\n\nbody",
    );
    import_prompt(
        directory.path(),
        "missing-program.md",
        "---\nname: missing-program\nexec: pm-program-that-does-not-exist\n---\n\nbody",
    );

    pm(directory.path())
        .args(["exec", "plain-exec"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "prompt has no exec command: plain-exec",
        ));
    pm(directory.path())
        .args(["exec", "missing-program"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "failed to start exec command `pm-program-that-does-not-exist`",
        ));
    pm(directory.path())
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("now").not())
        .stderr("");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn terminal_command(data_home: &Path, shell_command: &str) -> Command {
    let mut command = Command::new("script");
    command
        .env("XDG_DATA_HOME", data_home)
        .env("PM_BIN", assert_cmd::cargo::cargo_bin!("pm"))
        .env("TERM", "xterm")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR_FORCE")
        .timeout(std::time::Duration::from_secs(10));
    #[cfg(target_os = "macos")]
    command.args(["-q", "/dev/null", "sh", "-c", shell_command]);
    #[cfg(target_os = "linux")]
    command.args(["-qec", shell_command, "/dev/null"]);
    command
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn exec_shows_progress_for_piped_input_until_visible_output() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "slow.md",
        "---\nname: slow\nexec: sh -c 'printf hidden >&2; sleep 0.6; cat'\n---\n\n{{input}}",
    );
    let result = terminal_command(
        directory.path(),
        r#"printf payload | "$PM_BIN" exec slow --silent"#,
    )
    .assert()
    .success();
    let text = String::from_utf8_lossy(&result.get_output().stdout);
    assert!(!text.contains("hidden"), "{text:?}");
    let (before, _) = text.split_once("payload").unwrap();
    assert!(before.contains("Running sh... "), "{text:?}");
    assert!(before.ends_with('\r'), "{text:?}");

    pm(directory.path())
        .args(["exec", "slow", "--silent"])
        .write_stdin("payload")
        .assert()
        .success()
        .stdout("payload")
        .stderr("");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn interactive_terminal_confirms_input_and_clears_progress_before_output() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "wait.md",
        "---\nname: wait\nexec: sh -c 'sleep 0.5; printf result; sleep 0.4'\n---\n\n{{details=fallback}}",
    );

    // script sends terminal EOF when its stdin closes.
    for (action, color) in [("get", false), ("exec", true)] {
        let mut command =
            terminal_command(directory.path(), &format!(r#""$PM_BIN" {action} wait -i"#));
        command.env(if color { "CLICOLOR_FORCE" } else { "NO_COLOR" }, "1");
        let result = command.assert().success();
        let text = String::from_utf8_lossy(&result.get_output().stdout);
        if color {
            assert!(
                text.contains("\x1b[32m✓\x1b[0m Received 0 characters"),
                "{text:?}"
            );
            let (before, after) = text.split_once("result").unwrap();
            assert!(before.contains("Running sh... "), "{text:?}");
            assert!(before.ends_with('\r'), "{text:?}");
            assert!(!after.contains("Running"), "{text:?}");
        } else {
            assert!(text.contains("✓ Received 0 characters"), "{text:?}");
            assert!(!text.contains('\x1b'), "{text:?}");
        }
    }
}

#[test]
fn interactive_get_prompts_for_missing_variables_and_keeps_stdout_clean() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "interactive-shared.md",
        "---\nname: interactive-shared\n---\n\nShared {{ details }}",
    );
    import_prompt(
        directory.path(),
        "interactive.md",
        "---\nname: interactive\n---\n\n{{ provided }}\n{{ prompt:interactive-shared }}\n{{ provided }}",
    );

    pm(directory.path())
        .args([
            "get",
            "interactive",
            "--interactive",
            "-v",
            "provided=fixed",
        ])
        .write_stdin("\nfirst line\nsecond line\n\nEOF\n")
        .assert()
        .success()
        .stdout("fixed\nShared first line\nsecond line\nfixed")
        .stderr(
            "[1/1] details\nEnter or paste the value. Finish with a line containing only `EOF`, or press Ctrl-D on an empty line.\n",
        );
}

#[test]
fn interactive_get_prompts_before_applying_defaults() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "interactive-defaults.md",
        "---\nname: interactive-defaults\n---\n\n{{provided=fallback}}/{{language}}/{{language=rust}}/{{input=fallback}}",
    );

    pm(directory.path())
        .args(["get", "interactive-defaults", "-i", "-v", "provided=fixed"])
        .write_stdin("go\nEOF\nEOF\n")
        .assert()
        .success()
        .stdout("fixed/go/go/")
        .stderr(
            "[1/2] language\nEnter or paste the value. Finish with a line containing only `EOF`, or press Ctrl-D on an empty line.\n[2/2] input\nEnter or paste the value. Finish with a line containing only `EOF`, or press Ctrl-D on an empty line.\n",
        );
}

#[test]
fn interactive_get_fails_without_a_completed_value() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "interactive-incomplete.md",
        "---\nname: interactive-incomplete\n---\n\n{{details}}",
    );

    pm(directory.path())
        .args(["get", "interactive-incomplete", "--interactive"])
        .write_stdin("unfinished\n")
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "interactive input ended before completing variable: details",
        ));
}

#[test]
fn non_tty_input_fulfills_input_even_when_empty() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "empty.md",
        "---\nname: empty-input\n---\n\nBefore{{input}}After",
    );

    pm(directory.path())
        .args(["get", "empty-input"])
        .write_stdin("")
        .assert()
        .success()
        .stdout("BeforeAfter")
        .stderr("");
}

#[test]
fn piped_input_overrides_its_default_including_when_empty() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "default-input.md",
        "---\nname: default-input\n---\n\n{{input=fallback}}",
    );

    pm(directory.path())
        .args(["get", "default-input"])
        .write_stdin("piped")
        .assert()
        .success()
        .stdout("piped")
        .stderr("");

    pm(directory.path())
        .args(["get", "default-input"])
        .write_stdin("")
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

#[test]
fn removed_file_option_is_rejected_and_duplicate_variables_fail() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "variable.md",
        "---\nname: variable-test\n---\n\n{{source}}",
    );

    pm(directory.path())
        .args(["get", "variable-test", "--file", "source=source.txt"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("unexpected argument '--file'"));

    pm(directory.path())
        .args([
            "get",
            "variable-test",
            "-v",
            "source=first",
            "-v",
            "source=second",
        ])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "duplicate variable source: source",
        ));
}

#[test]
fn export_remove_import_round_trip_preserves_content_tags_and_exec() {
    let directory = TempDir::new().unwrap();
    let original = "---\nname: round-trip\ndescription: A test\ntags:\n  - zeta\n  - alpha\nexec: codex exec -\n---\n\nBody\n\n{{input}}";
    import_prompt(directory.path(), "original.md", original);

    let exported = pm(directory.path())
        .args(["export", "round-trip"])
        .output()
        .unwrap();
    assert!(exported.status.success());
    assert!(exported.stderr.is_empty());
    let exported_markdown = String::from_utf8(exported.stdout).unwrap();
    let exported_path = directory.path().join("exported.md");
    fs::write(&exported_path, &exported_markdown).unwrap();

    pm(directory.path())
        .args(["rm", "round-trip", "--force"])
        .assert()
        .success()
        .stdout("")
        .stderr("");
    pm(directory.path())
        .args(["import", exported_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout("")
        .stderr("");
    pm(directory.path())
        .args(["export", "round-trip"])
        .assert()
        .success()
        .stdout(exported_markdown)
        .stderr("");
}

#[test]
fn import_rejects_invalid_template_syntax() {
    let directory = TempDir::new().unwrap();
    let path = write_prompt(
        directory.path(),
        "invalid-template.md",
        "---\nname: invalid-template\n---\n\n{{ daily report content }}",
    );

    pm(directory.path())
        .args(["import", path.to_str().unwrap()])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "invalid template syntax at line 5, column 1: invalid expression `{{ daily report content }}`",
        ));

    let conflicting = write_prompt(
        directory.path(),
        "conflicting-defaults.md",
        "---\nname: conflicting-defaults\n---\n\n{{language=rust}}\n{{language=go}}",
    );
    pm(directory.path())
        .args(["import", conflicting.to_str().unwrap()])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "invalid template syntax at line 6, column 1: conflicting defaults for variable `language`",
        ));
}

#[test]
fn import_rejects_invalid_exec_commands() {
    let directory = TempDir::new().unwrap();
    let empty = write_prompt(
        directory.path(),
        "empty-exec.md",
        "---\nname: empty-exec\nexec: '  '\n---\n\nbody",
    );
    pm(directory.path())
        .args(["import", empty.to_str().unwrap()])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("exec command must not be empty"));

    let invalid = write_prompt(
        directory.path(),
        "invalid-exec.md",
        "---\nname: invalid-exec\nexec: \"codex '\"\n---\n\nbody",
    );
    pm(directory.path())
        .args(["import", invalid.to_str().unwrap()])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("invalid exec command"));
}

#[test]
fn list_renders_a_table_and_search_has_a_stable_line_format() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "beta.md",
        "---\nname: beta\ndescription: Mongo\tcheck\ntags:\n  - database\nexec: codex exec -\n---\n\nOther body",
    );
    import_prompt(
        directory.path(),
        "alpha.md",
        "---\nname: alpha\ndescription: First\ntags:\n  - coding\n---\n\nMongo keyword",
    );

    pm(directory.path())
        .arg("list")
        .env("PAGER", "false")
        .assert()
        .success()
        .stdout(
            predicate::str::is_match(
                "^ID  NAME   USES  LAST USE\n──  ─────  ─{4}  ─{8}\n2   alpha  0     -\n1   beta   0     -\n$",
            )
            .unwrap(),
        )
        .stderr("");
    pm(directory.path())
        .args(["list", "--tag", "coding"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ID  NAME   USES"))
        .stdout(predicate::str::contains("\n2   alpha  "))
        .stderr("");
    pm(directory.path())
        .args(["list", "-q"])
        .env("CLICOLOR_FORCE", "1")
        .env("PAGER", "false")
        .assert()
        .success()
        .stdout("alpha\nbeta\n")
        .stderr("");
    pm(directory.path())
        .args(["list", "--full"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ID  NAME   TAGS"))
        .stdout(predicate::str::contains("FAVORITE  USES  CREATED AT"))
        .stdout(predicate::str::contains("coding"))
        .stdout(predicate::str::contains("database"))
        .stdout(predicate::str::contains("codex exec -"))
        .stdout(predicate::str::contains("Mongo check"))
        .stderr("");
    pm(directory.path())
        .args(["list", "--full", "--quiet"])
        .assert()
        .failure()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("cannot be used with"));
    pm(directory.path())
        .args(["search", "Mongo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("2\talpha\tFirst\n"))
        .stdout(predicate::str::contains("1\tbeta\tMongo check\n"))
        .stderr("");
    pm(directory.path())
        .args(["search", "Mongo", "--name-only"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains(
            "unexpected argument '--name-only'",
        ));
}

#[test]
fn list_help_explains_default_full_and_quiet_output() {
    let directory = TempDir::new().unwrap();

    pm(directory.path())
        .args(["list", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Show all prompt metadata except content",
        ))
        .stdout(predicate::str::contains("Print only prompt names"))
        .stdout(predicate::str::contains("pm list --quiet | fzf"))
        .stderr("");
}

#[test]
fn list_filters_prompts_by_group_prefix() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "weekly.md",
        "---\nname: work/week-report\n---\n\nweekly",
    );
    import_prompt(
        directory.path(),
        "monthly.md",
        "---\nname: work/month-report\n---\n\nmonthly",
    );
    import_prompt(
        directory.path(),
        "personal.md",
        "---\nname: personal/week-report\n---\n\npersonal",
    );
    import_prompt(
        directory.path(),
        "workbench.md",
        "---\nname: workbench/report\n---\n\nworkbench",
    );

    pm(directory.path())
        .args(["list", "work/"])
        .assert()
        .success()
        .stdout(predicate::str::contains("work/month-report"))
        .stdout(predicate::str::contains("work/week-report"))
        .stdout(predicate::str::contains("personal/week-report").not())
        .stdout(predicate::str::contains("workbench/report").not())
        .stderr("");

    pm(directory.path())
        .args(["list", "work"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "prompt group must end with '/': work",
        ));
}

#[test]
fn list_supports_sorting_and_favorite_filters() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "alpha-list.md",
        "---\nname: alpha-list\ntags:\n  - coding\n---\n\nbody",
    );
    import_prompt(
        directory.path(),
        "beta-list.md",
        "---\nname: beta-list\ntags:\n  - coding\n---\n\nbody",
    );
    pm(directory.path())
        .args(["get", "beta-list"])
        .assert()
        .success();
    pm(directory.path())
        .args(["favorite", "beta-list"])
        .assert()
        .success()
        .stdout("")
        .stderr("");

    pm(directory.path())
        .args(["list", "--tag", "coding", "--favorite"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\n2   beta-list  "))
        .stderr("");
    pm(directory.path())
        .args(["list", "--sort", "used"])
        .assert()
        .success()
        .stdout(
            predicate::str::is_match(
                "^ID  NAME        USES  LAST USE\n[^\n]*\n2   beta-list   1     (now|[^\n]+ ago)\n1   alpha-list  0     -\n$",
            )
            .unwrap(),
        )
        .stderr("");
    pm(directory.path())
        .args(["list", "-r"])
        .assert()
        .success()
        .stdout(
            predicate::str::is_match(
                "^ID  NAME        USES  LAST USE\n[^\n]*\n1   alpha-list  0     -\n2   beta-list   1     (now|[^\n]+ ago)\n$",
            )
            .unwrap(),
        )
        .stderr("");

    pm(directory.path())
        .args(["favorite", "beta-list", "--remove"])
        .assert()
        .success();
    pm(directory.path())
        .args(["list", "--favorite"])
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

#[test]
fn export_all_writes_one_markdown_file_per_prompt() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "one.md",
        "---\nname: export-one\n---\n\none",
    );
    import_prompt(
        directory.path(),
        "two.md",
        "---\nname: export-two\n---\n\ntwo",
    );
    import_prompt(
        directory.path(),
        "grouped.md",
        "---\nname: work/week-report\n---\n\ngrouped",
    );
    let output = directory.path().join("backup");

    for _ in 0..2 {
        pm(directory.path())
            .args(["export", "--all", output.to_str().unwrap()])
            .assert()
            .success()
            .stdout("")
            .stderr("");
    }
    assert!(
        fs::read_to_string(output.join("export-one.md"))
            .unwrap()
            .ends_with("\n\none")
    );
    assert!(
        fs::read_to_string(output.join("export-two.md"))
            .unwrap()
            .ends_with("\n\ntwo")
    );
    assert!(
        fs::read_to_string(output.join("work/week-report.md"))
            .unwrap()
            .ends_with("\n\ngrouped")
    );
}

#[cfg(unix)]
#[test]
fn history_and_diff_include_atomic_edit_versions() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "history.md",
        "---\nname: versioned\ntags:\n  - first\n---\n\nversion one",
    );
    let editor = directory.path().join("history-editor.sh");
    fs::write(
        &editor,
        "#!/bin/sh\nprintf '%s' '---\nname: versioned\ntags:\n  - second\nexec: codex exec -\n---\n\nversion two' > \"$1\"\n",
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();
    pm(directory.path())
        .env("VISUAL", &editor)
        .args(["edit", "versioned"])
        .assert()
        .success();

    pm(directory.path())
        .args(["history", "versioned"])
        .assert()
        .success()
        .stdout(
            predicate::str::is_match(
                "^VERSION  CREATED AT +NAME\\n─{7}  ─{16}  ─{9}\\n2 +[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}  versioned\\n1 +[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}  versioned\\n$",
            )
            .unwrap(),
        )
        .stderr("");
    pm(directory.path())
        .args(["history", "versioned", "diff", "1", "2"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--- versioned@1"))
        .stdout(predicate::str::contains("+++ versioned@2"))
        .stdout(predicate::str::contains("-version one"))
        .stdout(predicate::str::contains("+version two"))
        .stdout(predicate::str::contains("+exec: codex exec -"))
        .stderr("");
}

#[test]
fn get_expands_nested_prompt_composition_and_rejects_cycles() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "rules.md",
        "---\nname: shared-rules\n---\n\nRules for {{language}}.",
    );
    import_prompt(
        directory.path(),
        "middle.md",
        "---\nname: middle\n---\n\n{{prompt:shared-rules}}",
    );
    import_prompt(
        directory.path(),
        "composed.md",
        "---\nname: composed\n---\n\nStart\n{{prompt:middle}}\n{{input}}",
    );
    pm(directory.path())
        .args(["get", "composed", "-v", "language=rust"])
        .write_stdin("code")
        .assert()
        .success()
        .stdout("Start\nRules for rust.\ncode")
        .stderr("");

    import_prompt(
        directory.path(),
        "cycle-a.md",
        "---\nname: cycle-a\n---\n\n{{prompt:cycle-b}}",
    );
    import_prompt(
        directory.path(),
        "cycle-b.md",
        "---\nname: cycle-b\n---\n\n{{prompt:cycle-a}}",
    );
    pm(directory.path())
        .args(["get", "cycle-a"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "prompt composition cycle: cycle-a -> cycle-b -> cycle-a",
        ));
}

#[test]
fn dynamic_completion_reads_prompt_names_from_the_database() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "dynamic.md",
        "---\nname: dynamic-name\n---\n\nbody",
    );

    pm(directory.path())
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .env("_CLAP_IFS", "\n")
        .args(["--", "pm", "get", "dynamic"])
        .assert()
        .success()
        .stdout(predicate::str::contains("dynamic-name"))
        .stderr("");
    pm(directory.path())
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .env("_CLAP_IFS", "\n")
        .args(["--", "pm", "exec", "dynamic"])
        .assert()
        .success()
        .stdout(predicate::str::contains("dynamic-name"))
        .stderr("");
    pm(directory.path())
        .args(["completions", "zsh", "--dynamic"])
        .assert()
        .success()
        .stdout(predicate::str::contains("_clap_dynamic_completer_pm"))
        .stderr("");
}

#[test]
fn get_help_shows_codex_usage_examples() {
    let directory = TempDir::new().unwrap();
    pm(directory.path())
        .args(["get", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("codex \"$(pm get prompt-name)\"").and(
                predicate::str::contains("pm get prompt-name | codex exec -"),
            ),
        )
        .stderr("");
}

#[test]
fn exec_help_shows_configured_command_and_appended_argument_examples() {
    let directory = TempDir::new().unwrap();
    pm(directory.path())
        .args(["exec", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("pm exec prompt-name").and(predicate::str::contains(
                "pm exec prompt-name -- --model gpt-5.4",
            )),
        )
        .stderr("");
}

#[test]
fn document_commands_explain_the_prompt_format() {
    let directory = TempDir::new().unwrap();

    for command in ["add", "edit", "import", "export"] {
        pm(directory.path())
            .args([command, "--help"])
            .assert()
            .success()
            .stdout(predicate::str::contains("Prompt document format:"))
            .stdout(predicate::str::contains("name: code-review"))
            .stdout(predicate::str::contains(
                "description, tags, and exec fields are optional",
            ))
            .stdout(predicate::str::contains(
                "Variables use {{name}} or {{name=default}}",
            ))
            .stderr("");
    }
}

#[test]
fn completions_help_explains_generation_and_installation() {
    let directory = TempDir::new().unwrap();
    pm(directory.path())
        .args(["completions", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("written to stdout")
                .and(predicate::str::contains("pm completions zsh --dynamic"))
                .and(predicate::str::contains(
                    "~/.local/share/bash-completion/completions/pm",
                ))
                .and(predicate::str::contains(
                    "~/.config/fish/completions/pm.fish",
                )),
        )
        .stderr("");
}

#[test]
fn completions_do_not_open_the_database() {
    let directory = TempDir::new().unwrap();
    pm(directory.path())
        .args(["completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::contains("_pm"))
        .stderr("");
    pm(directory.path())
        .args(["completions", "fish"])
        .assert()
        .success()
        .stdout(predicate::str::contains("complete -c pm"))
        .stderr("");
    assert!(!directory.path().join("pm/pm.db").exists());
}

#[cfg(unix)]
#[test]
fn get_pick_renders_the_prompt_selected_by_external_fzf() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "alpha-pick.md",
        "---\nname: alpha-pick\n---\n\nalpha body",
    );
    import_prompt(
        directory.path(),
        "beta-pick.md",
        "---\nname: beta-pick\n---\n\n{{language}} beta body",
    );
    let binary_directory = directory.path().join("bin");
    fs::create_dir(&binary_directory).unwrap();
    let fzf = binary_directory.join("fzf");
    fs::write(&fzf, "#!/bin/sh\nsed -n '2p'\n").unwrap();
    fs::set_permissions(&fzf, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!(
        "{}:{}",
        binary_directory.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    pm(directory.path())
        .env("PATH", path)
        .args(["get", "--pick", "-v", "language=rust"])
        .assert()
        .success()
        .stdout("rust beta body")
        .stderr("");
}

#[test]
fn get_pick_reports_a_missing_fzf() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "pick.md",
        "---\nname: pick-me\n---\n\nbody",
    );

    pm(directory.path())
        .env("PATH", "")
        .args(["get", "--pick"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("fzf is not installed"));
}

#[test]
fn missing_prompt_fails_and_remove_without_input_keeps_prompt() {
    let directory = TempDir::new().unwrap();
    pm(directory.path())
        .args(["get", "does-not-exist"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("prompt not found: does-not-exist"));

    import_prompt(
        directory.path(),
        "remove.md",
        "---\nname: remove-me\n---\n\nbody",
    );
    pm(directory.path())
        .args(["rm", "remove-me"])
        .write_stdin("")
        .assert()
        .success()
        .stdout("")
        .stderr("Remove prompt 'remove-me'? [y/N] ");
    pm(directory.path())
        .args(["get", "remove-me"])
        .assert()
        .success()
        .stdout("body")
        .stderr("");
}

#[test]
fn removes_multiple_prompts_with_force() {
    let directory = TempDir::new().unwrap();
    for name in ["first", "second"] {
        import_prompt(
            directory.path(),
            &format!("{name}.md"),
            &format!("---\nname: {name}\n---\n\nbody"),
        );
    }
    pm(directory.path())
        .args(["rm", "first", "second", "--force"])
        .assert()
        .success()
        .stdout("")
        .stderr("");
    pm(directory.path())
        .args(["list", "--quiet"])
        .assert()
        .success()
        .stdout("");
}

#[test]
fn remove_reads_each_piped_confirmation_and_keeps_declined_or_unanswered_prompts() {
    let directory = TempDir::new().unwrap();
    for name in ["first", "second", "third", "fourth"] {
        import_prompt(
            directory.path(),
            &format!("{name}.md"),
            &format!("---\nname: {name}\n---\n\nbody"),
        );
    }
    pm(directory.path())
        .args(["rm", "first", "second", "third", "fourth"])
        .write_stdin("y\nn\nYES\n")
        .assert().success().stdout("")
        .stderr("Remove prompt 'first'? [y/N] Remove prompt 'second'? [y/N] Remove prompt 'third'? [y/N] Remove prompt 'fourth'? [y/N] ");
    for name in ["first", "third"] {
        pm(directory.path())
            .args(["get", name])
            .assert()
            .failure()
            .stderr(predicate::str::contains(format!(
                "prompt not found: {name}"
            )));
    }
    for name in ["second", "fourth"] {
        pm(directory.path())
            .args(["get", name])
            .assert()
            .success()
            .stdout("body");
    }
}

#[test]
fn remove_stops_at_missing_target_without_undoing_prior_deletions() {
    let directory = TempDir::new().unwrap();
    for name in ["first", "last"] {
        import_prompt(
            directory.path(),
            &format!("{name}.md"),
            &format!("---\nname: {name}\n---\n\nbody"),
        );
    }
    pm(directory.path())
        .args(["rm", "first", "missing", "last"])
        .write_stdin("yes\nyes\nyes\n")
        .assert()
        .failure()
        .stdout("")
        .stderr(
            predicate::str::contains("prompt not found: missing")
                .and(predicate::str::contains("Remove prompt 'missing'").not())
                .and(predicate::str::contains("Remove prompt 'last'").not()),
        );
    pm(directory.path())
        .args(["get", "first"])
        .assert()
        .failure();
    pm(directory.path())
        .args(["get", "last"])
        .assert()
        .success()
        .stdout("body");
}

#[test]
fn remove_requires_at_least_one_name() {
    let directory = TempDir::new().unwrap();
    pm(directory.path())
        .arg("rm")
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("<NAME>..."));
}

#[test]
fn remove_alias_is_visible_and_removes_a_prompt() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "remove-alias.md",
        "---\nname: remove-alias\n---\n\nbody",
    );

    pm(directory.path())
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("alias: remove"))
        .stderr("");
    pm(directory.path())
        .args(["remove", "remove-alias", "--force"])
        .assert()
        .success()
        .stdout("")
        .stderr("");
    pm(directory.path())
        .args(["get", "remove-alias"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("prompt not found: remove-alias"));
}

#[cfg(unix)]
#[test]
fn add_opens_a_document_with_commented_optional_fields() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let snapshot = directory.path().join("initial.md");
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\ncp \"$1\" \"$EDITOR_SNAPSHOT\"\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    pm(directory.path())
        .env("VISUAL", &editor)
        .env("EDITOR_SNAPSHOT", &snapshot)
        .args(["add", "review"])
        .write_stdin("Review {{input}}")
        .assert()
        .success()
        .stdout("");
    assert_eq!(
        fs::read_to_string(snapshot).unwrap(),
        "---\nname: review        # required, unique\ndescription:        # optional, short description\ntags:               # optional, YAML list\n  # - coding\n  # - review\nexec:               # optional, e.g. codex exec -\n---\n\nReview {{input}}"
    );
    pm(directory.path())
        .args(["get", "review", "-v", "input=code"])
        .assert()
        .success()
        .stdout("Review code");
}

#[cfg(unix)]
#[test]
fn add_shows_a_non_persistent_prompt_content_placeholder() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let snapshot = directory.path().join("initial.md");
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\ncp \"$1\" \"$EDITOR_SNAPSHOT\"\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    pm(directory.path())
        .env("VISUAL", &editor)
        .env("EDITOR_SNAPSHOT", &snapshot)
        .args(["add", "empty"])
        .assert()
        .success()
        .stdout("")
        .stderr("\nempty\n  Warning  Prompt was not created: content is empty.\n\n");
    assert!(
        fs::read_to_string(snapshot)
            .unwrap()
            .ends_with("\n\n<!-- Enter prompt content here. -->")
    );
    pm(directory.path())
        .args(["get", "empty"])
        .assert()
        .failure()
        .stdout("")
        .stderr(predicate::str::contains("prompt not found: empty"));
}

#[cfg(unix)]
#[test]
fn add_rejects_an_existing_name_before_opening_the_editor() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "existing.md",
        "---\nname: existing\n---\n\nbody",
    );

    let marker = directory.path().join("editor-opened");
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\ntouch \"$EDITOR_MARKER\"\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    pm(directory.path())
        .env("VISUAL", &editor)
        .env("EDITOR_MARKER", &marker)
        .args(["add", "existing"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("prompt already exists: existing"));
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn edit_uses_an_external_editor_and_protects_the_original_on_failure() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "created.md",
        "---\nname: created\ntags:\n  - test\n---\n\nfirst body",
    );
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\nexit 7\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    pm(directory.path())
        .env("VISUAL", &editor)
        .args(["edit", "created"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("editor exited with status"));
    pm(directory.path())
        .args(["get", "created"])
        .assert()
        .success()
        .stdout("first body");

    fs::write(
        &editor,
        "#!/bin/sh\nprintf '%s' '---\nname: created\n---\n\n{{ daily report content }}' > \"$1\"\n",
    )
    .unwrap();
    pm(directory.path())
        .env("VISUAL", &editor)
        .args(["edit", "created"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "invalid template syntax at line 5, column 1: invalid expression `{{ daily report content }}`",
        ));
    pm(directory.path())
        .args(["get", "created"])
        .assert()
        .success()
        .stdout("first body");

    fs::write(
        &editor,
        "#!/bin/sh\nprintf '%s' '---\n---\n\ninvalid' > \"$1\"\n",
    )
    .unwrap();
    pm(directory.path())
        .env("VISUAL", &editor)
        .args(["edit", "created"])
        .assert()
        .failure()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("invalid YAML front matter"));
    pm(directory.path())
        .args(["get", "created"])
        .assert()
        .success()
        .stdout("first body");
}

#[cfg(unix)]
#[test]
fn edit_does_not_overwrite_a_replacement_with_the_same_name() {
    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "job.md",
        "---\nname: job\n---\n\noriginal",
    );
    let editor = write_prompt(
        directory.path(),
        "editor.sh",
        r#"set -e
"$PM" rm job --force
printf replacement | "$PM" add job --no-edit
printf ' edited' >> "$1"
"#,
    );
    pm(directory.path())
        .env("EDITOR", format!("sh '{}'", editor.display()))
        .env("PM", assert_cmd::cargo::cargo_bin!("pm"))
        .args(["edit", "job"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("prompt not found: job"));
    pm(directory.path())
        .args(["get", "job"])
        .assert()
        .success()
        .stdout("replacement");
}

#[cfg(unix)]
#[test]
fn edit_opens_the_same_document_structure_as_add() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    import_prompt(
        directory.path(),
        "created.md",
        "---\nname: created\n---\n\nfirst body",
    );
    let snapshot = directory.path().join("initial.md");
    let editor = directory.path().join("editor.sh");
    fs::write(&editor, "#!/bin/sh\ncp \"$1\" \"$EDITOR_SNAPSHOT\"\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    pm(directory.path())
        .env("VISUAL", &editor)
        .env("EDITOR_SNAPSHOT", &snapshot)
        .args(["edit", "created"])
        .assert()
        .success()
        .stdout("")
        .stderr("");
    assert_eq!(
        fs::read_to_string(snapshot).unwrap(),
        "---\nname: created       # required, unique\ndescription:        # optional, short description\ntags:               # optional, YAML list\n  # - coding\n  # - review\nexec:               # optional, e.g. codex exec -\n---\n\nfirst body"
    );
}

#[test]
fn invalid_cli_arguments_use_exit_code_two() {
    let directory = TempDir::new().unwrap();
    pm(directory.path())
        .args(["get", "test", "-v", "invalid"])
        .assert()
        .failure()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("expected KEY=VALUE"));

    pm(directory.path())
        .args(["get", "test", "--pick"])
        .assert()
        .failure()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("cannot be used with"));
}

fn store_lint_prompt(directory: &Path, name: &str, content: &str) {
    let mut database = prompt_manager::db::Database::open(&directory.join("pm/pm.db")).unwrap();
    database
        .create_prompt(&prompt_manager::prompt::PromptDocument {
            name: name.into(),
            description: None,
            content: content.into(),
            tags: vec![],
            exec: Some("this-command-must-not-run".into()),
        })
        .unwrap();
}

#[test]
fn lint_checks_references_without_variable_values_or_side_effects() {
    let directory = TempDir::new().unwrap();
    store_lint_prompt(directory.path(), "all", "{{input}} {{value}}");
    store_lint_prompt(directory.path(), "root", "{{prompt:all}}");
    let path = directory.path().join("pm/pm.db");
    let mut database = prompt_manager::db::Database::open(&path).unwrap();
    let before = database.get_prompt("root").unwrap();
    pm(directory.path())
        .args(["lint", "root"])
        .assert()
        .success()
        .stdout("")
        .stderr("\nChecked 2 prompts · 0 errors · 0 warnings\n\n");
    pm(directory.path())
        .args(["lint", "all"])
        .assert()
        .success();
    assert_eq!(database.get_prompt("root").unwrap(), before);
    assert_eq!(database.prompt_history("root").unwrap().len(), 1);
    assert_eq!(database.get_prompt("all").unwrap().use_count, 0);
}

#[test]
fn lint_all_reports_errors_and_continues_to_other_prompts() {
    let directory = TempDir::new().unwrap();
    store_lint_prompt(directory.path(), "broken", "text\n{{invalid name}}");
    store_lint_prompt(directory.path(), "unclosed", "{{value");
    store_lint_prompt(directory.path(), "defaults", "{{x=a}} {{x=b}}");
    store_lint_prompt(directory.path(), "missing", "中文 {{prompt:absent}}");
    store_lint_prompt(directory.path(), "valid", "{{input}}");
    pm(directory.path())
        .args(["lint", "--all"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "broken\n  Error  invalid template syntax at line 2, column 1",
        ))
        .stderr(predicate::str::contains("unclosed `{{`"))
        .stderr(predicate::str::contains(
            "conflicting defaults for variable `x`",
        ))
        .stderr(predicate::str::contains(
            "missing\n  Error  Prompt not found: absent (line 1, column 4)",
        ))
        .stderr(predicate::str::contains(
            "Checked 5 prompts · 4 errors · 0 warnings",
        ));
}

#[test]
fn lint_reports_cycles_and_conflicts_after_composition() {
    let directory = TempDir::new().unwrap();
    store_lint_prompt(directory.path(), "a", "{{prompt:b}}");
    store_lint_prompt(directory.path(), "b", "{{prompt:a}}");
    store_lint_prompt(directory.path(), "shared", "{{language=rust}}");
    store_lint_prompt(
        directory.path(),
        "root",
        "{{prompt:shared}}\n{{language=go}}",
    );
    pm(directory.path())
        .args(["lint", "a"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "prompt composition cycle: a -> b -> a",
        ));
    pm(directory.path())
        .args(["lint", "root"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("root\n  Error  Expanded content:"))
        .stderr(predicate::str::contains(
            "conflicting defaults for variable `language`",
        ));
}

#[test]
fn lint_reports_a_cycle_even_after_a_missing_reference() {
    let directory = TempDir::new().unwrap();
    store_lint_prompt(
        directory.path(),
        "root",
        "{{prompt:missing}} {{prompt:root}}",
    );
    pm(directory.path())
        .args(["lint", "root"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains(
            "Prompt not found: missing (line 1, column 1)",
        ))
        .stderr(predicate::str::contains(
            "prompt composition cycle: root -> root",
        ))
        .stderr(predicate::str::contains(
            "Checked 1 prompt · 2 errors · 0 warnings",
        ));
    pm(directory.path())
        .args(["get", "root"])
        .assert()
        .code(1)
        .stdout("")
        .stderr("Error  prompt not found: missing\n");
}

#[test]
fn lint_warnings_succeed_and_check_shared_sources_once() {
    let directory = TempDir::new().unwrap();
    store_lint_prompt(directory.path(), "empty", " \n");
    store_lint_prompt(directory.path(), "shared", "中文 {value}\n{value}");
    store_lint_prompt(
        directory.path(),
        "root",
        "{{prompt:shared}} {{prompt:shared}}",
    );
    pm(directory.path())
        .args(["lint", "--all"])
        .assert()
        .success()
        .stdout("")
        .stderr(predicate::str::contains(
            "empty\n  Warning  Content is empty",
        ))
        .stderr(predicate::str::contains(
            "shared\n  Warning  Single-brace variable at line 1, column 4",
        ))
        .stderr(predicate::str::contains(
            "  Warning  Single-brace variable at line 2, column 1",
        ))
        .stderr(predicate::str::contains(
            "Checked 3 prompts · 0 errors · 3 warnings",
        ));
}

#[test]
fn lint_checks_syntax_in_referenced_prompts() {
    let directory = TempDir::new().unwrap();
    store_lint_prompt(directory.path(), "child", "{{bad name}}");
    store_lint_prompt(directory.path(), "root", "{{prompt:child}}");
    pm(directory.path())
        .args(["lint", "root"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "child\n  Error  invalid template syntax at line 1, column 1",
        ));
}

#[test]
fn lint_requires_one_target_and_handles_empty_database() {
    let directory = TempDir::new().unwrap();
    pm(directory.path()).args(["lint"]).assert().code(2);
    pm(directory.path())
        .args(["lint", "name", "--all"])
        .assert()
        .code(2);
    pm(directory.path())
        .args(["lint", "missing"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("prompt not found: missing"));
    pm(directory.path())
        .args(["lint", "--all"])
        .assert()
        .success()
        .stdout("")
        .stderr("\nChecked 0 prompts · 0 errors · 0 warnings\n\n");
}

#[test]
fn lint_formats_grouped_diagnostics_and_respects_color_preferences() {
    let directory = TempDir::new().unwrap();
    store_lint_prompt(directory.path(), "uninstall-app", "Run{ app_name }");
    let expected = "\nuninstall-app\n  Warning  Single-brace variable at line 1, column 4\n           Replace: { app_name }  →  {{ app_name }}\n\nChecked 1 prompt · 0 errors · 1 warning\n\n";
    pm(directory.path())
        .env("NO_COLOR", "1")
        .args(["lint", "uninstall-app"])
        .assert()
        .success()
        .stdout("")
        .stderr(expected);
    let output = pm(directory.path())
        .env_remove("NO_COLOR")
        .env("CLICOLOR_FORCE", "1")
        .args(["lint", "uninstall-app"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let colored = String::from_utf8(output.stderr).unwrap();
    assert!(colored.contains("\u{1b}["));
    assert_eq!(anstream::adapter::strip_str(&colored).to_string(), expected);
}

#[cfg(unix)]
#[test]
fn add_and_edit_use_lint_diagnostics_and_respect_color_preferences() {
    let directory = TempDir::new().unwrap();
    let body = "卸载 { app }\n{ app }";
    let expected = "\nuninstall-app\n  Warning  Single-brace variable at line 1, column 4\n           Replace: { app }  →  {{ app }}\n  Warning  Single-brace variable at line 2, column 1\n           Replace: { app }  →  {{ app }}\n\n";
    pm(directory.path())
        .env("NO_COLOR", "1")
        .args(["add", "uninstall-app", "--no-edit"])
        .write_stdin(body)
        .assert()
        .success()
        .stdout("")
        .stderr(expected);
    for command in ["add", "edit", "lint"] {
        let data = TempDir::new().unwrap();
        if command != "add" {
            store_lint_prompt(data.path(), "uninstall-app", body);
        }
        let mut invocation = pm(data.path());
        invocation
            .env_remove("NO_COLOR")
            .env("CLICOLOR_FORCE", "1")
            .env("EDITOR", "true")
            .args([command, "uninstall-app"]);
        if command == "add" {
            invocation.arg("--no-edit").write_stdin(body);
        }
        let output = invocation
            .assert()
            .success()
            .stdout("")
            .get_output()
            .clone();
        let colored = String::from_utf8(output.stderr).unwrap();
        assert!(colored.contains("\u{1b}[1m\u{1b}[33mWarning"));
        let plain = anstream::adapter::strip_str(&colored).to_string();
        if command == "lint" {
            assert_eq!(
                plain,
                format!("{expected}Checked 1 prompt · 0 errors · 2 warnings\n\n")
            );
        } else {
            assert_eq!(plain, expected);
        }
    }
    pm(directory.path())
        .env("NO_COLOR", "1")
        .env("EDITOR", "true")
        .args(["edit", "uninstall-app"])
        .assert()
        .success()
        .stdout("")
        .stderr(expected);
}

#[test]
fn command_errors_use_consistent_labels_and_respect_color_preferences() {
    let directory = TempDir::new().unwrap();
    let expected = "Error  prompt not found: missing\n";
    pm(directory.path())
        .env("NO_COLOR", "1")
        .args(["get", "missing"])
        .assert()
        .failure()
        .stdout("")
        .stderr(expected);
    let output = pm(directory.path())
        .env_remove("NO_COLOR")
        .env("CLICOLOR_FORCE", "1")
        .args(["get", "missing"])
        .assert()
        .failure()
        .stdout("")
        .get_output()
        .clone();
    let colored = String::from_utf8(output.stderr).unwrap();
    assert!(colored.contains("\u{1b}[1m\u{1b}[31mError"));
    assert_eq!(anstream::adapter::strip_str(&colored).to_string(), expected);
}
