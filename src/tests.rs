use super::*;
use openidea_plugin::{CommitChange, mock::MockHost};

fn change(name: &str, body: &str) -> CommitChange {
    let rows = body
        .lines()
        .map(|line| format!("+{line}\n"))
        .collect::<String>();
    CommitChange {
        repository: "/project".into(),
        path: format!("/project/{name}"),
        status: "added".into(),
        diff: Some(format!(
            "--- /dev/null\n+++ b/{name}\n@@ -0,0 +1,{} @@\n{rows}",
            body.lines().count()
        )),
        ..Default::default()
    }
}

fn draft(changes: Vec<CommitChange>) -> CommitDraft {
    CommitDraft {
        changes,
        ..Default::default()
    }
}

fn problems(mock: &MockHost, draft: &CommitDraft) -> Vec<CommitProblem> {
    Guard::default()
        .check("guard", draft, &mock.invocation())
        .unwrap()
}

fn review(mock: &MockHost, navigate: bool) -> Option<String> {
    let mut guard = Guard::default();
    let before = mock.notifications().len();
    let capabilities = if navigate {
        vec!["project.read".into()]
    } else {
        vec![]
    };
    guard
        .activate(&Context {
            capabilities,
            ..Default::default()
        })
        .unwrap();
    let result = guard
        .run_command("review", &mock.invocation(), None)
        .unwrap();
    assert_eq!(
        result, None,
        "toolbar commands must show their own feedback"
    );
    let events = mock.notifications();
    events.get(before).map(|event| {
        assert_eq!(event.title, TITLE);
        event.body.clone()
    })
}

#[test]
fn only_selected_additions_can_raise_a_line_warning() {
    let mock = MockHost::install().with_capabilities(&["vcs.read"]);
    let mut file = change("feature.ts", "");
    file.status = "modified".into();
    file.diff = Some(
        "@@ -12,3 +12,3 @@\n-debugger;\n+save();\n debugger;\n x\n\
                      @@ -30 +30,2 @@\n x\n+  test.only('y', testY);\n"
            .into(),
    );
    let mut deleted = change(".env", "API_KEY=synthetic-38");
    deleted.status = "deleted".into();
    let results = problems(&mock, &draft(vec![file, deleted]));
    assert_eq!(results.len(), 1);
    let loc = results[0].location.as_ref().unwrap();
    assert_eq!(loc.path, "/project/feature.ts");
    assert_eq!(loc.range.start, Position::new(30, 6));
    assert!(results[0].message.contains("focused test"));
}

#[test]
fn handles_local_files_renames_templates_and_binary_stores() {
    let mock = MockHost::install();
    for path in [
        ".env",
        "a/.env.production.local",
        ".env.prod",
        ".env.private",
        ".env.secrets",
        "prod/keys.P12",
        ".aws/credentials",
        ".config/gh/hosts.yml",
        ".config/gcloud/application_default_credentials.json",
        "backup/.docker/config.json",
        ".terraform.d/credentials.tfrc.json",
        ".zsh_history",
        ".bash_history",
        ".git-credentials",
        "data.tfstate.backup",
        "id_ed25519",
        "id_ed25519_sk",
        "_netrc",
        ".idea/workspace.xml",
        "app/.DS_Store",
        "local.properties",
    ] {
        let mut file = change(path, "");
        file.diff = None;
        file.status = "renamed".into();
        file.old_path = Some("/project/other".into());
        let found = problems(&mock, &draft(vec![file]));
        assert_eq!(found.len(), 1, "{path}");
        assert_eq!(
            found[0].location.as_ref().unwrap().path,
            format!("/project/{path}")
        );
    }
    for path in [
        ".env.example",
        ".env.sample",
        ".env.local.example",
        "id_rsa.pub",
        "cert.pem",
        "env.ts",
        "backup.aws/credentials",
        "my.docker/config.json",
        "hosts.yml",
        "public/id_ed25519_sk.pub",
        "terraform/credentials.tfrc.json.example",
        "old.kube/config",
        "dev.idea/workspace.xml",
    ] {
        assert!(
            problems(&mock, &draft(vec![change(path, "API_KEY=YOUR_API_KEY")])).is_empty(),
            "{path}"
        );
    }
    let mut old = change(".env", "PORT=8080");
    old.status = "modified".into();
    assert!(problems(&mock, &draft(vec![old])).is_empty());
}

#[test]
fn groups_new_dependency_and_cache_files_without_hiding_content_or_other_roots() {
    let m = MockHost::install();
    let mut elsewhere = change("web/node_modules/example/index.js", "import './start'");
    elsewhere.repository = "/other".into();
    elsewhere.path = "/other/web/node_modules/example/index.js".into();
    let mut old = change("app/.gradle/cache.bin", "");
    old.status = "modified".into();
    let d = draft(vec![
        change("web/node_modules/foo/index.js", "const a = 1"),
        change("web/node_modules/foo/node_modules/bar/test.js", "debugger;"),
        change(
            "web/node_modules/foo/lib/key.js",
            "const token = 'synthetic-38';",
        ),
        change("web/node_modules/baz/index.js", "const b = 2"),
        change("app/.venv/bin/python", ""),
        change("app/.venv/lib/__pycache__/one.pyc", ""),
        change("app/__pycache__/two.pyc", ""),
        elsewhere,
        old,
    ]);
    let report = scan(&d, &Options::load());
    let items = review_items(&report, Language::current(), &d);
    assert_eq!(items.len(), 6);
    assert_eq!(
        items
            .iter()
            .filter(|i| i.label.starts_with("Generated folder"))
            .count(),
        4
    );
    assert!(items[0].label.starts_with("Possible credential"));
    assert!(items.last().unwrap().label.starts_with("Breakpoint"));
    m.set_setting("localFiles", "false");
    assert_eq!(problems(&m, &d).len(), 2);
}

#[test]
fn generated_folder_checks_require_a_known_directory_and_a_non_placeholder_file() {
    let m = MockHost::install();
    for folder in [
        "node_modules",
        ".venv",
        "__pycache__",
        ".gradle",
        ".terraform",
        ".mypy_cache",
        ".ruff_cache",
        ".pytest_cache",
        ".dart_tool",
    ] {
        let name = format!("app/{folder}/file");
        let result = problems(&m, &draft(vec![change(&name, "")]));
        assert_eq!(result.len(), 1, "{name}");
        assert!(result[0].message.contains("generated folder"));
        assert_eq!(
            result[0].location.as_ref().unwrap().path,
            format!("/project/{name}")
        );
    }
    for path in [
        "app/node_modules/.gitkeep",
        ".venv/.gitignore",
        ".gradle/.keep",
        "web/node_modules",
        ".terraform.lock.hcl",
        "app/build.gradle",
        "app/gradle/wrapper/gradle-wrapper.jar",
        "infra/.terraform.d/README.md",
        "libs/mynode_modules/one",
        "test/node_modules-copy/x",
        "vendor/lib.go",
        "dist/app.js",
        "build/conf.yml",
        "venv/example.py",
        "packages/foo/package-lock.json",
    ] {
        assert!(
            problems(&m, &draft(vec![change(path, "")])).is_empty(),
            "{path}"
        );
    }
}

#[test]
fn a_conflict_block_is_reported_once_even_in_an_unopened_text_file() {
    let m = MockHost::install();
    let selected = draft(vec![
        change(
            "settings.json",
            "{\n<<<<<<< HEAD\n1\n=======\n2\n>>>>>>> fix\n}",
        ),
        change("second.txt", ">>>>>>> feature"),
        change(
            "article.rst",
            "Heading\n=======\n>>>>>>>\n   <<<<<<< quoted",
        ),
    ]);
    let found = problems(&m, &selected);
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|p| p.message.contains("merge conflict")));
    assert_eq!(found[0].location.as_ref().unwrap().range.start.line, 1);
    assert_eq!(
        found[1].location.as_ref().unwrap().path,
        "/project/second.txt"
    );
}

#[test]
fn protects_each_git_root_and_keeps_paths_distinguishable() {
    let m = MockHost::install();
    m.set_setting("protectedPaths", r#""config/dev.yaml""#);
    let mut second = change("config/dev.yaml", "port: 8000");
    second.repository = "C:/code/other".into();
    second.path = "C:/code/other/config/dev.yaml".into();
    second.status = "modified".into();
    let d = draft(vec![change("config/dev.yaml", "port: 9000"), second]);
    let report = scan(&d, &Options::load());
    let items = review_items(&report, Language::current(), &d);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].label, "Keep local · /project/config/dev.yaml");
    assert_eq!(items[1].label, "Keep local · C:/code/other/config/dev.yaml");
}

#[test]
fn picker_labels_explain_the_rule_and_skip_the_common_parent_of_git_roots() {
    let m = MockHost::install();
    let mut changes = vec![];
    for folder in ["api", "api-v2", "site/api"] {
        let mut file = change("test.js", "test.only('today', run);");
        file.repository = format!("/home/user/work/{folder}");
        file.path = format!("{}/test.js", file.repository);
        changes.push(file);
    }
    let d = draft(changes);
    let report = scan(&d, &Options::load());
    let items = review_items(&report, Language::current(), &d);
    assert_eq!(items[0].label, "Focused test · api/test.js:1");
    assert_eq!(items[1].label, "Focused test · api-v2/test.js:1");
    assert_eq!(items[2].label, "Focused test · site/api/test.js:1");
    m.set_locale("zh-CN");
    assert_eq!(
        review_items(&report, Language::current(), &d)[0].label,
        "单独运行的测试 · api/test.js:1"
    );
}

#[test]
fn protected_folders_match_only_under_the_configured_root_and_follow_renames() {
    let m = MockHost::install();
    m.set_setting("localFiles", "false");
    m.set_setting(
        "protectedPaths",
        r#""./config/local/, private\\, notes, ./, ,""#,
    );
    let mut tracked = change("config/local/team/settings.json", "{}");
    tracked.status = "modified".into();
    let mut moved = change("public.toml", "port=5000");
    moved.status = "renamed".into();
    moved.old_path = Some("/project/private/config.toml".into());
    let d = draft(vec![
        tracked,
        moved,
        change("private/one.txt", ""),
        change("config/locality/main.yaml", ""),
        change("app/config/local/one.txt", ""),
        change("notes/subdir/test.txt", ""),
        change("config/Local/misc.yml", ""),
        change("public.txt", ""),
    ]);
    let found = problems(&m, &d);
    let paths = found
        .iter()
        .map(|p| p.location.as_ref().unwrap().path.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        [
            "/project/config/local/team/settings.json",
            "/project/public.toml",
            "/project/private/one.txt"
        ]
    );
}

#[test]
fn protected_paths_follow_renames_out_of_a_local_path() {
    let m = MockHost::install();
    m.set_setting("protectedPaths", r#""config/dev.yaml""#);
    let mut renamed = change("config/main.yaml", "name: dev");
    renamed.old_path = Some("/project/config/dev.yaml".into());
    renamed.status = "renamed".into();
    let mut unrelated = renamed.clone();
    unrelated.old_path = Some("/other/config/dev.yaml".into());
    let mut deleted = change("config/dev.yaml", "");
    deleted.status = "deleted".into();
    let results = problems(&m, &draft(vec![renamed, unrelated, deleted]));
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].location.as_ref().unwrap().path,
        "/project/config/main.yaml"
    );
}

#[test]
fn truncated_content_without_a_patch_is_not_a_clean_binary() {
    let m = MockHost::install();
    let mut cut = change("app.txt", "");
    cut.truncated = true;
    cut.diff = None;
    let results = problems(&m, &draft(vec![cut]));
    assert_eq!(results.len(), 1);
    assert!(results[0].message.contains("incomplete"));
}

#[test]
fn checks_pasted_unquoted_assignments_without_flagging_conventional_subjects() {
    let m = MockHost::install();
    let mut d = draft(vec![]);
    d.message = "token: improve-rotation\n\nUse API_KEY=${ENV_NAME}".into();
    assert!(problems(&m, &d).is_empty());
    d.message = "fix: update config\n\nDB_PASSWORD=synthetic-38".into();
    let found = problems(&m, &d);
    assert_eq!(found.len(), 1);
    assert!(found[0].location.is_none());
    assert!(!found[0].message.contains("synthetic"));
}

#[test]
fn a_template_name_never_exempts_the_contents() {
    let mock = MockHost::install();
    let d = draft(vec![change(".env.example", "API_KEY=synthetic-38")]);
    let results = problems(&mock, &d);
    assert_eq!(results.len(), 1);
    assert!(results[0].message.contains("credential"));
}

#[test]
fn checks_build_arguments_and_local_configuration_without_reading_the_file() {
    let m = MockHost::install().with_capabilities(&["vcs.read"]);
    for (name, line) in [
        ("build/Dockerfile", "ENV API_TOKEN=synthetic-38"),
        ("Containerfile.dev", "ARG API_KEY=synthetic-38"),
        ("deploy/build.Dockerfile", "ENV PASSWORD=synthetic-38"),
        ("tools/login.zsh", "export DB_PASSWORD=synthetic-38"),
        ("config/.env.prod", "CLIENT_SECRET=synthetic-38"),
    ] {
        let mut file = change(name, line);
        file.status = "modified".into();
        let findings = problems(&m, &draft(vec![file]));
        assert_eq!(findings.len(), 1, "{name}");
        assert!(findings[0].message.contains("credential"));
        assert!(!findings[0].message.contains("synthetic"));
    }
    for (path, line) in [
        ("Dockerfile", "ENV API_TOKEN=${TOKEN}"),
        ("Containerfile", "RUN --mount=type=secret,id=token echo ok"),
        ("Dockerfile.ts", "const password = local_config.password;"),
    ] {
        assert!(problems(&m, &draft(vec![change(path, line)])).is_empty());
    }
}

#[test]
fn project_preferences_control_noise_and_keep_custom_paths_guarded() {
    let mock = MockHost::install();
    for key in ["debuggers", "focusedTests", "localFiles", "literalSecrets"] {
        mock.set_setting(key, "false");
    }
    mock.set_setting("protectedPaths", r#""./config/local.toml, app/dev.yml""#);
    let mut personal = change("config/local.toml", "port=5000");
    personal.status = "modified".into();
    let selected = draft(vec![
        personal,
        change("other/config/local.toml", "port=3000"),
        change(".env", "PASSWORD=sample-89"),
        change("test.ts", "it.only('test', run);\ndebugger;"),
        change("other.ts", "// @no-commit"),
    ]);
    let found = problems(&mock, &selected);
    assert_eq!(found.len(), 2);
    assert!(found[0].message.contains("marked this file"));
    assert!(found[1].message.contains("DO NOT COMMIT"));
}

#[test]
fn message_and_source_values_never_reach_results_and_offsets_are_utf16() {
    let mock = MockHost::install();
    let sample = ["ghp_", &"z".repeat(36)].concat();
    let mut selected = draft(vec![change("keys.txt", &format!("⚡🔑 {sample}"))]);
    selected.message = format!("config change\n\ncopied {sample}");
    let results = problems(&mock, &selected);
    assert_eq!(results.len(), 2);
    assert!(results[0].location.is_none());
    assert_eq!(
        results[1].location.as_ref().unwrap().range.start,
        Position::new(0, 4)
    );
    let report = scan(&selected, &Options::load());
    let items = review_items(&report, Language::current(), &selected);
    assert_eq!(items[0].label, "Commit message");
    assert_eq!(items[1].label, "Access token · keys.txt:1");
    let output = format!("{results:?} {items:?}");
    assert!(!output.contains("zzzz"));
    assert!(!output.contains("copied"));
}

#[test]
fn warnings_are_bounded_and_late_secrets_still_come_first() {
    let mock = MockHost::install();
    let selected = draft(vec![
        change("spec.ts", &"debugger;\n".repeat(150)),
        change("deploy.yml", "password: sample-89"),
    ]);
    let found = problems(&mock, &selected);
    assert_eq!(found.len(), INLINE_LIMIT + 1);
    assert!(found[0].message.contains("credential"));
    assert!(found.last().unwrap().message.contains("141 more"));
    let report = scan(&selected, &Options::load());
    assert_eq!(report.total, 151);
    assert_eq!(report.hits.len(), 100);
}

#[test]
fn manual_review_matches_the_draft_without_a_write() {
    let mock = MockHost::install();
    let selected = draft(vec![change("app.py", "print('x')\n   breakpoint()")]);
    mock.set_commit_draft(Some(selected.clone()));
    mock.add_file(
        "/project/app.py",
        "unselected\nprint('x')\n   breakpoint()\n",
    );
    mock.answer_next_prompt(Some(&["0"]));
    assert_eq!(review(&mock, true), None);
    assert_eq!(mock.opened_locations(), [("/project/app.py".into(), 2, 3)]);
    assert_eq!(mock.commit_draft(), Some(selected));
}

#[test]
fn cancelled_review_missing_permissions_and_stale_source_never_guess() {
    let mock = MockHost::install().with_capabilities(&["vcs.read"]);
    mock.set_commit_draft(Some(draft(vec![change("x.go", "runtime.Breakpoint()")])));
    mock.answer_next_prompt(None);
    assert_eq!(review(&mock, false), None);
    mock.answer_next_prompt(Some(&["0"]));
    assert!(review(&mock, false).unwrap().contains("file links"));
    let note = mock.notifications_with_actions();
    assert_eq!(note.len(), 1);
    let action = &note[0].actions[0];
    assert_eq!(action.label, "Open permissions");
    assert_eq!(mock.opened_permissions(), 0);
    Guard::default()
        .run_command(
            &action.command,
            &mock.invocation(),
            action.argument.as_deref(),
        )
        .unwrap();
    assert_eq!(mock.opened_permissions(), 1);
    assert!(mock.opened_locations().is_empty());
    let expected = Position::new(0, 2);
    assert_eq!(locate("old\nx\nx", "x", expected), None);
    assert_eq!(locate("changed", "x", expected), None);
    assert_eq!(locate("x\r\n", "x", expected), Some(expected));
}

#[test]
fn truncated_and_malformed_drafts_are_never_reported_as_clean() {
    let mock = MockHost::install();
    let mut cut = change("a.bin", "");
    cut.diff = Some(String::new());
    cut.truncated = true;
    let mut bad = change("b.js", "");
    bad.diff = Some("@@ broken\n+debugger;\n".into());
    let d = draft(vec![cut, bad]);
    let results = problems(&mock, &d);
    assert_eq!(results.len(), 1);
    assert!(results[0].message.contains("incomplete"));
    mock.set_commit_draft(Some(d));
    assert!(review(&mock, true).unwrap().contains("incomplete"));
    assert_eq!(mock.notifications().len(), 1);
    assert_eq!(mock.notifications()[0].level, NotificationLevel::Warning);
}

#[test]
fn no_repository_no_selection_binary_and_clean_have_different_results() {
    let mock = MockHost::install();
    assert!(review(&mock, false).unwrap().contains("Git project"));
    mock.set_commit_draft(Some(CommitDraft::default()));
    assert!(review(&mock, false).unwrap().contains("Select files"));
    let mut image = change("image.png", "");
    image.diff = None;
    mock.set_commit_draft(Some(draft(vec![image])));
    assert!(review(&mock, false).unwrap().contains("name only: 1"));
    mock.set_commit_draft(Some(draft(vec![change("main.rs", "fn main() {}")])));
    let message = review(&mock, false).unwrap();
    assert!(message.contains("No matches"));
    assert!(message.contains("1 added line."));
    assert_eq!(mock.notifications().len(), 4);
    assert_eq!(mock.notifications()[3].level, NotificationLevel::Info);
}

#[test]
fn selected_message_and_stale_file_feedback_are_visible_and_redacted() {
    let mock = MockHost::install();
    let mut dirty = draft(vec![change("app.py", "breakpoint()")]);
    dirty.message = "password=synthetic-private-value".into();
    mock.set_commit_draft(Some(dirty));
    mock.answer_next_prompt(Some(&["0"]));
    let message = review(&mock, true).unwrap();
    assert!(message.contains("commit message"));
    assert!(!message.contains("synthetic"));
    mock.add_file("/project/app.py", "print('fixed')");
    mock.answer_next_prompt(Some(&["1"]));
    assert!(review(&mock, true).unwrap().contains("selected diff"));
    assert!(mock.opened_locations().is_empty());
    assert_eq!(mock.notifications().len(), 2);
}

#[test]
fn localized_warnings_follow_the_current_ide_language() {
    let mock = MockHost::install();
    let d = draft(vec![change("app.py", "breakpoint()")]);
    mock.set_locale("zh-CN");
    assert!(problems(&mock, &d)[0].message.contains("断点"));
    mock.set_locale("fr");
    assert!(problems(&mock, &d)[0].message.contains("breakpoint"));
}

#[test]
fn paths_are_from_the_host_and_picker_labels_escape_control_characters() {
    let _mock = MockHost::install();
    let mut file = change("a\n\u{202e}b.js", "debugger;");
    file.diff = Some("+++ b/other.js\n@@ -0,0 +1 @@\n+debugger;\n".into());
    let d = draft(vec![file]);
    let report = scan(&d, &Options::load());
    let items = review_items(&report, Language::current(), &d);
    assert_eq!(items[0].label, "Text direction · a��b.js");
    assert_eq!(items[1].label, "Breakpoint · a��b.js:1");
    assert!(!format!("{items:?}").contains('\u{202e}'));
}

#[test]
fn direction_overrides_are_distinct_from_ordinary_multilingual_text() {
    let m = MockHost::install();
    let mut d = draft(vec![
        change(
            "notes.txt",
            "עברית العربية 中文 \u{2067}hello\u{2069}\n\\u202e",
        ),
        change("index.js", "  // 🧭 \u{202e}review"),
        change("readme\u{202d}.txt", ""),
    ]);
    d.message = "Update \u{202d}docs".into();
    let found = problems(&m, &d);
    assert_eq!(found.len(), 3);
    assert!(found[0].location.is_none());
    assert!(found[0].message.contains("commit message"));
    assert!(!found[0].message.contains("secret"));
    let at = &found
        .iter()
        .filter_map(|p| p.location.as_ref())
        .find(|l| l.path.ends_with("index.js"))
        .unwrap()
        .range
        .start;
    assert_eq!(*at, Position::new(0, 8));
    assert!(found.iter().all(|p| p.message.contains("direction")));
    assert!(
        !found
            .iter()
            .any(|p| p.message.contains(['\u{202e}', '\u{202d}']))
    );
    m.set_locale("zh-CN");
    assert!(problems(&m, &d).iter().all(|p| p.message.contains("方向")));
}

#[test]
fn long_locations_keep_the_file_and_line_visible_and_parent_path_searchable() {
    let _m = MockHost::install();
    let path = "packages/clients/管理/checkout/pages/verification/components/checkout.test.ts";
    let d = draft(vec![change(path, "\n\ntest.only('demo', run)")]);
    let report = scan(&d, &Options::load());
    let item = &review_items(&report, Language::current(), &d)[0];
    assert_eq!(item.label, "Focused test · checkout.test.ts:3");
    assert_eq!(item.description.as_deref(), Some(path));
}
