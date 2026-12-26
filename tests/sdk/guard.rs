//! Integration tests compiled in the pinned ide-host workspace by tests/host.sh.
#[rustfmt::skip]
mod common;

use ide_core::ipc_path::to_ipc;
use ide_host::plugins::*;
use ide_plugin::{HostError, Invocation, Limits, Prompt};
use ide_vcs::{CommitOptions, HunkRange, PartialCommitFile, PartialCommitHunk};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Weak};

const ID: &str = "norosaroyan.git-commit-guard";

struct Workspace(PathBuf, serde_json::Map<String, serde_json::Value>);

impl PluginWorkspace for Workspace {
    fn projects(&self) -> Vec<PathBuf> {
        vec![self.0.clone()]
    }
    fn buffer_text(&self, _: &Path) -> Option<String> {
        None
    }
    fn document(&self, _: &Path) -> Option<(u64, String)> {
        None
    }
    fn apply_edits(
        &self,
        _: &Path,
        _: u64,
        _: &[ide_core::TextEdit],
        _: bool,
    ) -> Result<u64, HostError> {
        panic!("no writes expected")
    }
    fn trusted(&self, _: &Path) -> bool {
        true
    }
    fn project_of(&self, _: &str) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn plugin_settings(
        &self,
        plugin: &str,
        root: Option<&Path>,
    ) -> serde_json::Map<String, serde_json::Value> {
        if plugin == ID && root == Some(self.0.as_path()) {
            self.1.clone()
        } else {
            Default::default()
        }
    }
    fn publish_diagnostics(
        &self,
        _: &str,
        _: &Path,
        _: Vec<ide_core::Diagnostic>,
    ) -> Result<(), HostError> {
        panic!("no diagnostic publishing expected")
    }
}

#[derive(Default)]
struct Window {
    selection: Option<CommitSelection>,
    prompts: Vec<String>,
    notices: Vec<String>,
    buttons: Vec<ide_plugin::NotificationAction>,
    permissions_opened: usize,
    opened: Vec<(PathBuf, u32, u32)>,
}

struct Fixture {
    _tmp: tempfile::TempDir,
    host: Arc<PluginHost>,
    project: PathBuf,
    window: Arc<Mutex<Window>>,
}

impl Fixture {
    fn new(navigate: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().canonicalize().unwrap().join("repo");
        std::fs::create_dir(&project).unwrap();
        let window = Arc::new(Mutex::new(Window::default()));
        let slot = Arc::new(Mutex::new(Weak::<PluginHost>::new()));
        let (w, s) = (window.clone(), slot.clone());
        let sink = Arc::new(move |_: Option<&str>, event: PluginEvent| {
            let Some(host) = s.lock().upgrade() else {
                return;
            };
            match event {
                PluginEvent::CommitRequested {
                    request_id,
                    request,
                    ..
                } => {
                    assert_eq!(request, CommitRequest::Selection);
                    let selection = w.lock().selection.clone().unwrap();
                    std::thread::spawn(move || {
                        assert!(
                            host.answer_commit(&request_id, CommitAnswer::Selection { selection })
                        );
                    });
                }
                PluginEvent::PromptRequested {
                    prompt_id, prompt, ..
                } => {
                    let Prompt::QuickPick { title, items, .. } = prompt else {
                        panic!("expected review list")
                    };
                    w.lock()
                        .prompts
                        .push(serde_json::json!({"title":title,"items":items}).to_string());
                    let first = items[0].key.clone();
                    std::thread::spawn(move || {
                        assert!(host.answer_prompt(&prompt_id, Some(vec![first])));
                    });
                }
                PluginEvent::OpenLocation {
                    path, line, column, ..
                } => w.lock().opened.push((path.0, line, column)),
                PluginEvent::Notification {
                    plugin_id,
                    title,
                    body,
                    actions,
                    ..
                } if plugin_id == ID => {
                    assert_eq!(title, "Git Commit Guard");
                    let mut w = w.lock();
                    w.notices.push(body);
                    w.buttons.extend(actions);
                }
                PluginEvent::OpenSettings {
                    plugin_id,
                    permissions: true,
                    ..
                } if plugin_id == ID => {
                    w.lock().permissions_opened += 1;
                }
                _ => {}
            }
        });
        let host =
            Arc::new(PluginHost::new(tmp.path().join("plugins"), sink, Limits::default()).unwrap());
        *slot.lock() = Arc::downgrade(&host);
        host.set_workspace(Some(Arc::new(Workspace(
            project.clone(),
            Default::default(),
        ))));
        let archive = PathBuf::from(std::env::var("GUARD_ARCHIVE").unwrap());
        let dir = host.unpack_package(&archive).unwrap();
        let consent = if navigate {
            Consent::all()
        } else {
            Consent::default()
        };
        let info = host.install_from_dir(&dir, &consent).unwrap();
        host.release_package_preview(&dir);
        assert!(info.error.is_none(), "{:?}", info.error);
        let f = Self {
            _tmp: tmp,
            host,
            project,
            window,
        };
        f.git(&["init", "-q"]);
        f
    }

    fn git(&self, args: &[&str]) -> Vec<u8> {
        let out = Command::new("git")
            .current_dir(&self.project)
            .args(["-c", "user.name=Test", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.project.join(name), text).unwrap();
    }

    fn invocation(&self) -> Invocation {
        Invocation {
            client: Some("guard-test".into()),
            workspace_root: Some(self.project.clone()),
            ..Default::default()
        }
    }

    fn select(&self, names: &[&str]) -> CommitSelection {
        let options = CommitOptions {
            stage: names
                .iter()
                .map(|name| self.project.join(name).into())
                .collect(),
            ..Default::default()
        };
        CommitSelection {
            revision: 1,
            message: "Selected changes".into(),
            amend: false,
            repositories: vec![CommitSelectionRepo {
                root: self.project.clone().into(),
                options,
            }],
        }
    }

    fn check(&self, selection: CommitSelection) -> Vec<ide_plugin::CommitProblem> {
        let check = PluginCommitCheckRef {
            plugin_id: ID.into(),
            check: "guard".into(),
        };
        let mut results = self
            .host
            .commit_checks(
                self.invocation(),
                selection,
                vec![check],
                &ide_core::CancellationToken::new(),
            )
            .unwrap();
        assert_eq!(results.len(), 1);
        let result = results.remove(0);
        assert_eq!(result.title, "Git Commit Guard");
        assert_eq!(result.error, None);
        result.problems
    }

    fn review(&self, selection: CommitSelection) -> Option<String> {
        self.window.lock().selection = Some(selection);
        let before = self.window.lock().notices.len();
        let result = self
            .host
            .run_command(ID, "review", None, self.invocation())
            .unwrap();
        assert_eq!(result, None);
        self.window.lock().notices.get(before).cloned()
    }
}

#[test]
fn navigation_permissions_are_offered_only_after_picking_a_file() {
    let f = Fixture::new(false);
    f.write("main.py", "breakpoint()\n");
    let selection = f.select(&["main.py"]);
    assert_eq!(f.check(selection.clone()).len(), 1);
    assert!(f.window.lock().buttons.is_empty());
    f.review(selection);
    let action = f.window.lock().buttons[0].clone();
    assert_eq!(action.label, "Open permissions");
    assert_eq!(f.window.lock().permissions_opened, 0);
    f.host
        .run_command(
            ID,
            &action.command,
            action.argument.as_deref(),
            f.invocation(),
        )
        .unwrap();
    let window = f.window.lock();
    assert_eq!(window.permissions_opened, 1);
    assert_eq!(window.prompts.len(), 1);
    assert!(window.opened.is_empty());
}

#[test]
fn a_selected_dependency_tree_gets_one_warning_and_still_checks_every_file() {
    let f = Fixture::new(false);
    std::fs::create_dir_all(f.project.join("web/node_modules/example")).unwrap();
    let first = "web/node_modules/example/a.js";
    let last = "web/node_modules/example/z.js";
    f.write(first, "let count = 0;\n");
    f.write(last, "const api_key = 'synthetic-38';\n");
    let selected = f.select(&[first, last]);
    let result = f.check(selected.clone());
    assert_eq!(result.len(), 2);
    assert!(result[0].message.contains("credential"));
    assert!(result[1].message.contains("generated folder"));
    f.review(selected);
    let w = f.window.lock();
    assert!(w.prompts[0].contains("Generated folder"));
    assert!(!w.prompts[0].contains("synthetic-38"));
    assert!(w.opened.is_empty());
}

#[test]
fn control_characters_cannot_reorder_a_native_filename_link() {
    let f = Fixture::new(true);
    let file = "file\u{202e}name.txt";
    f.write(file, "example\n");
    let selection = f.select(&[file]);
    let results = f.check(selection.clone());
    assert_eq!(results.len(), 1);
    assert!(results[0].message.contains("direction"));
    assert!(results[0].path.is_none());
    f.review(selection);
    let w = f.window.lock();
    assert!(w.prompts[0].contains("file�name.txt"));
    assert!(!w.prompts[0].contains('\u{202e}'));
    assert_eq!(w.opened[0].0, f.project.join(file));
}

#[test]
fn cold_commit_check_without_project_read_uses_only_selected_changes() {
    let f = Fixture::new(false);
    let info = f.host.info_of(ID).unwrap();
    assert_eq!(info.capabilities.len(), 2);
    for cap in &info.capabilities {
        assert!(cap.reason_locales["zh"].contains("检查"));
    }
    assert!(info.description_locales["zh-CN"].contains("提交"));
    assert!(info.change_notes_locales["zh-CN"].contains("提交"));
    let assets = f.host.assets(ID, "commandIcon/").unwrap();
    assert_eq!(assets[0].0, "commandIcon/review");
    for menu in ["commit.message", "tools"] {
        assert!(
            f.host.ui_items("menus").iter().any(|i| i.plugin_id == ID
                && i.decl["command"] == "review"
                && i.decl["menu"] == menu)
        );
    }
    f.write("main.py", "print(1)\n");
    f.write("spec.ts", "it.only('single', run);\n");
    f.write(".env", "PORT=8080\n");
    assert!(f.check(f.select(&["main.py"])).is_empty());
    assert!(f.window.lock().notices.is_empty());
    assert!(
        f.review(f.select(&["main.py"]))
            .unwrap()
            .contains("1 added line.")
    );
    assert_eq!(f.window.lock().notices.len(), 1);
    let problems = f.check(f.select(&["spec.ts", ".env"]));
    assert_eq!(problems.len(), 2);
    assert_eq!(problems[0].path, Some(to_ipc(&f.project.join(".env"))));
    assert!(problems[1].message.contains("focused test"));
    let advice = f.review(f.select(&["spec.ts"])).unwrap();
    assert!(advice.contains("file links"));
    assert!(f.window.lock().opened.is_empty());
    f.write("main.py", "run()\nbreakpoint()\n");
    f.write("config.yml", "api_key: synthetic-private-value\n");
    let review = f.select(&["spec.ts", ".env", "main.py", "config.yml"]);
    let picker_for = |language| {
        f.host.set_ui_locale(language);
        f.review(review.clone());
        let w = f.window.lock();
        let prompt = w.prompts.last().unwrap();
        assert!(!prompt.contains("synthetic-private-value"));
        let picker: serde_json::Value = serde_json::from_str(prompt).unwrap();
        assert_eq!(picker["items"].as_array().unwrap().len(), 4);
        picker
    };
    let picker = picker_for("en");
    assert_eq!(
        picker["items"][0]["label"],
        "Possible credential · config.yml:1"
    );
    let translated = picker_for("zh-CN");
    assert!(translated["title"].as_str().unwrap().contains("匹配"));
    assert_eq!(translated["items"][3]["label"], "断点 · main.py:2");
    f.host.set_ui_locale("en");
    let fixture = serde_json::json!({
        "id": ID, "commands": f.host.ui_items("commands"), "menus": f.host.ui_items("menus"),
        "checks": f.host.ui_items("commitChecks"), "problems": problems,
        "selection": f.select(&["spec.ts", ".env"]), "icon":info.icon,"assets":assets,
        "locales":f.host.ui_items("locales"), "zh":f.host.assets(ID, "locale/zh").unwrap(),
        "settings":f.host.ui_items("settings"), "picker":picker, "pickerZh":translated
    });
    let root = PathBuf::from(std::env::var("GUARD_ROOT").unwrap());
    std::fs::write(root.join("dist/window-fixture.json"), fixture.to_string()).unwrap();
    assert!(f.git(&["diff", "--cached", "--name-only"]).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trusted_commit_command_checks_a_real_project_without_changing_its_index() {
    use ide_host::{Host, ops::project::project_trust_set};
    let f = Fixture::new(false);
    f.write(
        "build.Dockerfile",
        "FROM scratch\nARG API_KEY=synthetic-38\n",
    );
    f.write("parked.py", "breakpoint()\n");
    let selected = f.select(&["build.Dockerfile"]);
    let host = Arc::new(Host::new(common::host_config(f._tmp.path())));
    host.open_project("guard-test", &f.project).unwrap();
    host.set_plugin_host(&f.host);
    f.host
        .set_workspace(Some(Arc::new(HostWorkspace(Arc::downgrade(&host)))));
    let check = || {
        commit::plugin_commit_checks(
            &host,
            &f.host,
            "guard-test",
            selected.clone(),
            vec![PluginCommitCheckRef {
                plugin_id: ID.into(),
                check: "guard".into(),
            }],
            ide_core::RequestId::next(),
        )
    };
    project_trust_set(&host, f.project.clone(), false, false)
        .await
        .unwrap();
    assert!(check().await.is_err());
    project_trust_set(&host, f.project.clone(), true, false)
        .await
        .unwrap();
    let results = check().await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].error, None);
    let problems = &results[0].problems;
    assert_eq!(problems.len(), 1);
    assert!(problems[0].message.contains("credential"));
    assert!(!problems[0].message.contains("synthetic"));
    assert_eq!(problems[0].range.unwrap().start.line, 1);
    assert!(f.git(&["ls-files", "-s"]).is_empty());
}

#[test]
fn staged_content_and_exclusions_are_independent_of_the_working_tree() {
    let f = Fixture::new(false);
    f.write("index.js", "debugger;\n");
    f.write(".env", "PORT=8080\n");
    f.git(&["add", "."]);
    f.write("index.js", "start();\n");
    let index = f.git(&["ls-files", "-s"]);
    let mut staged = f.select(&[]);
    staged.repositories[0]
        .options
        .exclude
        .push(f.project.join(".env").into());
    let problems = f.check(staged.clone());
    assert_eq!(problems.len(), 1);
    assert!(problems[0].message.contains("breakpoint"));
    staged.repositories[0]
        .options
        .stage
        .push(f.project.join("index.js").into());
    assert!(f.check(staged).is_empty());
    assert_eq!(index, f.git(&["ls-files", "-s"]));
    assert_eq!(
        std::fs::read_to_string(f.project.join("index.js")).unwrap(),
        "start();\n"
    );
}

#[test]
fn partial_commit_respects_individual_included_lines_and_preserves_index() {
    let f = Fixture::new(true);
    let (base, edit) = (
        "start\nold one\nold two\nend\n",
        "start\ndebugger;\nrun();\nend\n",
    );
    f.write("app.ts", base);
    f.git(&["add", "."]);
    f.git(&["commit", "-qm", "base"]);
    f.write("app.ts", edit);
    f.write("parked.txt", "elsewhere\n");
    f.git(&["add", "parked.txt"]);
    let index = f.git(&["ls-files", "-s"]);
    let h = &ide_vcs::diff_hunks(base, edit)[0];
    let mut selected = f.select(&[]);
    let options = &mut selected.repositories[0].options;
    options.exclude.push(f.project.join("parked.txt").into());
    options.partial.push(PartialCommitFile {
        path: f.project.join("app.ts").into(),
        prepared: None,
        hunks: vec![],
        line_hunks: vec![PartialCommitHunk {
            range: HunkRange {
                start: h.start,
                lines: h.lines,
                old_start: h.old_start,
                old_lines: h.old_lines,
            },
            old_text: "old one\nold two\n".into(),
            new_text: "debugger;\nrun();\n".into(),
            deletions: vec![0, 1],
            additions: vec![1],
        }],
    });
    assert!(f.check(selected.clone()).is_empty());
    selected.repositories[0].options.partial[0].line_hunks[0].additions = vec![0];
    let results = f.check(selected);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].range.unwrap().start.line, 1);
    assert_eq!(index, f.git(&["ls-files", "-s"]));
    assert_eq!(
        std::fs::read_to_string(f.project.join("app.ts")).unwrap(),
        edit
    );
}

#[test]
fn review_opens_a_real_file_without_echoing_credentials() {
    let f = Fixture::new(true);
    let value = format!("ghp_{}", "z".repeat(36));
    f.write("keys.txt", &format!("note\n🔑 {value}\n"));
    let mut selection = f.select(&["keys.txt"]);
    assert_eq!(f.review(selection.clone()), None);
    let w = f.window.lock();
    assert!(w.prompts[0].contains("keys.txt:2"));
    assert!(!w.prompts[0].contains(&value));
    assert_eq!(w.opened, [(f.project.join("keys.txt"), 1, 3)]);
    drop(w);
    selection.message = format!("copied {value}");
    let results = f.check(selection);
    assert_eq!(results.len(), 2);
    assert!(results[0].path.is_none());
    assert!(!results.iter().any(|p| p.message.contains(&value)));
    assert!(f.git(&["diff", "--cached", "--name-only"]).is_empty());
}

#[test]
fn binaries_and_truncated_diffs_remain_distinguishable() {
    let f = Fixture::new(false);
    f.write("art.bin", "\0binary\0");
    assert!(
        f.review(f.select(&["art.bin"]))
            .unwrap()
            .contains("name only: 1")
    );
    f.write("vault.pfx", "\0binary\0");
    assert_eq!(f.check(f.select(&["vault.pfx"])).len(), 1);
    f.write(
        "large.ts",
        &"const count = Math.max(a, b);\n".repeat(40_000),
    );
    let found = f.check(f.select(&["large.ts"]));
    assert_eq!(found.len(), 1);
    assert!(found[0].message.contains("incomplete"));
}

#[test]
fn native_project_settings_apply_to_checks_and_manual_review() {
    let f = Fixture::new(false);
    std::fs::create_dir(f.project.join("scratch")).unwrap();
    f.write("scratch/notes.txt", "changes\n");
    f.write("debug.ts", "debugger;\n");
    f.write("local.toml", "port = 3000\n");
    let selection = f.select(&["debug.ts", "local.toml", "scratch/notes.txt"]);
    assert!(f.check(selection.clone())[0].message.contains("breakpoint"));
    let settings = serde_json::json!({"debuggers":false, "protectedPaths":"local.toml, scratch/"});
    f.host.set_workspace(Some(Arc::new(Workspace(
        f.project.clone(),
        settings.as_object().unwrap().clone(),
    ))));
    let results = f.check(selection.clone());
    assert_eq!(results.len(), 2);
    assert!(results[0].message.contains("marked this file"));
    assert!(f.review(selection).unwrap().contains("file links"));
    let prompts = &f.window.lock().prompts;
    assert!(prompts[0].contains("local.toml"));
    assert!(prompts[0].contains("scratch/notes.txt"));
    assert!(!prompts[0].contains("debug.ts"));
    assert!(f.git(&["diff", "--cached", "--name-only"]).is_empty());
}

#[test]
fn long_lines_keep_late_matches_and_use_the_installed_locale() {
    let f = Fixture::new(false);
    f.host.set_ui_locale("zh-CN");
    let line = format!("{};\n  breakpoint()\n", "abcde_".repeat(150_000));
    f.write("main.py", &line);
    let found = f.check(f.select(&["main.py"]));
    assert_eq!(found.len(), 1);
    assert!(found[0].message.contains("断点"));
    assert_eq!(found[0].range.unwrap().start.line, 1);
}

#[test]
fn near_limit_drafts_finish_with_default_host_budgets_and_keep_late_findings() {
    let f = Fixture::new(false);
    let selected = || f.select(&["generated.ts"]);
    f.write("generated.ts", "const value = 'ordinary';\n");
    assert!(f.check(selected()).is_empty());
    for (label, prefix, count) in [
        ("generated code", "const count = Math.max(a, b);\n", 33_000),
        ("minified asset", "abcde_", 165_000),
        ("dense assignments", "x:1,y:0,", 125_000),
        ("focused tests", "it.only('x', run);\n", 49_000),
    ] {
        let body = format!("{}\nconst token = 'synthetic-38';\n", prefix.repeat(count));
        f.write("generated.ts", &body);
        let start = std::time::Instant::now();
        let found = f.check(selected());
        eprintln!(
            "{label}, {} bytes including Git preparation: {:?}",
            body.len(),
            start.elapsed()
        );
        assert!(found[0].message.contains("credential"), "{label}");
        assert_eq!(
            found[0].range.unwrap().start.line,
            body.lines().count() as u32 - 1
        );
        assert!(!found.iter().any(|p| p.message.contains("synthetic")));
        assert_eq!(found.len(), if label == "focused tests" { 11 } else { 1 });
    }
    assert!(f.git(&["ls-files", "-s"]).is_empty());
}

#[test]
fn two_repositories_keep_same_named_files_distinct_in_review() {
    let f = Fixture::new(true);
    let nested = f.project.join("tools");
    std::fs::create_dir(&nested).unwrap();
    f.git(&["-C", "tools", "init", "-q"]);
    f.write("main.py", "breakpoint()\n");
    f.write("tools/main.py", "run()\nbreakpoint()\n");
    let mut selected = f.select(&["main.py"]);
    let mut second = f.select(&["tools/main.py"]).repositories.remove(0);
    second.root = nested.clone().into();
    selected.repositories.push(second);
    let found = f.check(selected.clone());
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].range.unwrap().start.line, 0);
    assert_eq!(found[1].range.unwrap().start.line, 1);
    f.review(selected);
    let prompt = &f.window.lock().prompts[0];
    assert!(prompt.contains("tools/main.py:2") && prompt.contains("main.py:1"));
    assert!(!prompt.contains(&to_ipc(&f.project)));
    assert!(f.git(&["ls-files", "-s"]).is_empty());
    assert!(f.git(&["-C", "tools", "ls-files", "-s"]).is_empty());
}
