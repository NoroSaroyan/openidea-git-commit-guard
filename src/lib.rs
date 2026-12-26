use openidea_plugin::{
    CommitDraft, Context, Error, Invocation, Location, NotificationAction, NotificationLevel,
    PickItem, Plugin, Position, Range,
    commit::{CommitChecks, CommitProblem},
    host, register_plugin,
};
use scan::{Hit, Issue, Options, Report, scan};
use std::path::Path;

mod code;
mod diff;
mod scan;
mod secrets;

#[cfg(test)]
mod tests;

register_plugin!(Guard, commit_checks);

#[derive(Default)]
struct Guard {
    navigate: bool,
}

const TITLE: &str = "Git Commit Guard";
const INLINE_LIMIT: usize = 10;

#[derive(Clone, Copy)]
struct Language {
    zh: bool,
}

impl Language {
    fn current() -> Self {
        Self {
            zh: host::locale().split('-').next() == Some("zh"),
        }
    }

    fn text(self, en: &'static str, zh: &'static str) -> &'static str {
        if self.zh { zh } else { en }
    }

    // Keep the reason in the picker's primary text, including in dark themes
    // where the IDE draws the smaller description with subdued contrast.
    fn reason(self, issue: Issue) -> &'static str {
        match issue {
            Issue::Message | Issue::MessageDirection => self.text("Commit message", "提交说明"),
            Issue::Direction | Issue::FileDirection => self.text("Text direction", "文字方向"),
            Issue::PrivateKey => self.text("Private key", "私钥"),
            Issue::Token => self.text("Access token", "访问令牌"),
            Issue::AccessId => self.text("AWS key ID", "AWS 密钥 ID"),
            Issue::Url => self.text("Credential in URL", "链接中的凭据"),
            Issue::Literal => self.text("Possible credential", "疑似凭据"),
            Issue::Protected => self.text("Keep local", "仅限本地"),
            Issue::CredentialsFile => self.text("Sensitive file", "敏感文件"),
            Issue::Environment => self.text("Environment file", "环境变量文件"),
            Issue::Local => self.text("Local file", "本地文件"),
            Issue::Generated => self.text("Generated folder", "自动生成的文件夹"),
            Issue::Conflict => self.text("Merge conflict", "合并冲突"),
            Issue::Marker => self.text("Do not commit", "请勿提交"),
            Issue::Debug => self.text("Breakpoint", "断点"),
            Issue::Focus => self.text("Focused test", "单独运行的测试"),
        }
    }

    fn message(self, issue: Issue) -> &'static str {
        match issue {
            Issue::Message => self.text(
                "Check the commit message for a possible secret.",
                "请检查提交说明中可能包含的密钥。",
            ),
            Issue::MessageDirection => self.text(
                "Check the text direction override in the commit message.",
                "请检查提交说明中强制改变文字方向的控制符。",
            ),
            Issue::FileDirection => self.text(
                "A file name overrides text direction. Use the shield to review it.",
                "文件名中有强制改变文字方向的控制符。请点击盾牌按钮检查。",
            ),
            Issue::Direction => self.text(
                "Check the hidden text direction override on this line.",
                "请检查此行中强制改变文字方向的隐藏控制符。",
            ),
            Issue::PrivateKey => self.text(
                "Remove the private key from this change.",
                "请从更改中移除私钥。",
            ),
            Issue::Token => self.text(
                "A value looks like an access token. Use a secret store.",
                "此值可能是访问令牌。请使用密钥管理工具。",
            ),
            Issue::AccessId => self.text(
                "Check whether this AWS access key ID belongs in Git.",
                "请确认是否应提交此 AWS 访问密钥 ID。",
            ),
            Issue::Url => self.text(
                "Check the URL for a password, token or access signature.",
                "请检查链接中是否包含密码、令牌或访问签名。",
            ),
            Issue::Literal => self.text(
                "Check for a hardcoded credential. Use a variable.",
                "可能存在硬编码的凭据。建议改用变量。",
            ),
            Issue::Protected => self.text(
                "You marked this file as local. Exclude it from Git.",
                "此文件已标记为仅限本地使用。请取消勾选。",
            ),
            Issue::CredentialsFile => self.text(
                "Check this file for credentials before committing.",
                "此文件可能包含凭据。提交前请检查。",
            ),
            Issue::Environment => self.text(
                "This .env file may be private. Consider a template.",
                "这可能是私有的 .env 文件。建议仅提交模板。",
            ),
            Issue::Local => self.text(
                "This file usually stays local. Review it first.",
                "此文件通常仅在本地使用。请确认是否提交。",
            ),
            Issue::Generated => self.text(
                "This file is in a generated folder. Check whether to exclude the whole folder.",
                "此文件位于自动生成的文件夹中。请检查是否应排除整个文件夹。",
            ),
            Issue::Conflict => self.text(
                "Resolve the merge conflict and remove its markers.",
                "请解决合并冲突并移除冲突标记。",
            ),
            Issue::Marker => self.text(
                "Review the change marked DO NOT COMMIT.",
                "请检查标有 DO NOT COMMIT 的更改。",
            ),
            Issue::Debug => self.text(
                "Check for a leftover breakpoint or debug helper.",
                "如果已完成调试，请移除此断点或调试代码。",
            ),
            Issue::Focus => self.text(
                "A focused test can skip the rest of the suite.",
                "此测试可能导致其他测试被跳过。请取消单独运行。",
            ),
        }
    }

    fn incomplete(self) -> &'static str {
        self.text(
            "The diff is incomplete or unreadable. Review the remaining changes manually.",
            "差异不完整或无法读取。请手动检查其余更改。",
        )
    }
}

impl CommitChecks for Guard {
    fn check(
        &mut self,
        check: &str,
        draft: &CommitDraft,
        _: &Invocation,
    ) -> Result<Vec<CommitProblem>, Error> {
        if check != "guard" {
            return Err(Error::Invalid("Unknown commit check".into()));
        }
        let lang = Language::current();
        let report = scan(draft, &Options::load());
        let mut problems = vec![];
        if report.incomplete > 0 {
            problems.push(CommitProblem::new(lang.incomplete()));
        }
        for hit in report.hits.iter().take(INLINE_LIMIT) {
            let mut problem = CommitProblem::new(lang.message(hit.issue));
            // The workbench makes the raw basename the link text. Never
            // render a misleading link; the manual picker escapes controls.
            if let Some(file) = hit.file
                && scan::direction_override(&file.path).is_none()
            {
                problem = problem.at(Location {
                    path: file.path.clone(),
                    range: Range::new(hit.position, hit.position),
                });
            }
            problems.push(problem);
        }
        if report.total > INLINE_LIMIT {
            let rest = report.total - INLINE_LIMIT;
            problems.push(CommitProblem::new(if lang.zh {
                format!("还有 {rest} 处匹配。点击盾牌按钮查看更多。")
            } else {
                format!("{rest} more. Use the shield above the commit message to review them.")
            }));
        }
        Ok(problems)
    }
}

impl Plugin for Guard {
    fn activate(&mut self, ctx: &Context) -> Result<(), Error> {
        self.navigate = ctx.has("project.read");
        Ok(())
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        argument: Option<&str>,
    ) -> Result<Option<String>, Error> {
        if id != "review" {
            return Err(Error::Invalid("Unknown command".into()));
        }
        if argument == Some("permissions") {
            host::open_permissions()?;
            return Ok(None);
        }
        // The toolbar and Tools menu discard a command's return value.
        if let Some(message) = self.review(ctx)? {
            host::notify(NotificationLevel::Info, TITLE, &message);
        }
        Ok(None)
    }
}

impl Guard {
    fn review(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let lang = Language::current();
        let draft = match host::pending_commit() {
            Ok(Some(draft)) => draft,
            Ok(None) => return Ok(Some(lang.text("Open a Git project to check a commit.", "请打开 Git 项目以检查提交。").into())),
            Err(Error::Cancelled) => return Ok(None),
            Err(_) => return Err(lang.text(
                "Couldn’t read the commit. Check the selection in a trusted Git project and try again.",
                "无法读取提交。请在受信任的 Git 项目中检查已选更改，然后重试。",
            ).into()),
        };
        let report = scan(&draft, &Options::load());
        if report.incomplete > 0 {
            host::notify(NotificationLevel::Warning, TITLE, lang.incomplete());
        }
        if report.hits.is_empty() {
            if report.incomplete > 0 {
                return Ok(None);
            }
            if draft.changes.is_empty() {
                return Ok(Some(
                    lang.text(
                        "Select files or lines in Commit, then check again.",
                        "请在提交窗口选择文件或行，然后重新检查。",
                    )
                    .into(),
                ));
            }
            let mut summary = if lang.zh {
                format!("提交说明、文件名和 {} 行新增内容均无匹配。", report.added)
            } else {
                format!(
                    "No matches in the message, file names or {} added {}.",
                    report.added,
                    if report.added == 1 { "line" } else { "lines" }
                )
            };
            summary.push_str(&binary_note(&report, lang));
            return Ok(Some(summary));
        }
        let items = review_items(&report, lang, &draft);
        let mut title = if lang.zh {
            format!("{TITLE} · {} 处匹配", report.total)
        } else {
            format!(
                "{TITLE} · {} {}",
                report.total,
                if report.total == 1 {
                    "match"
                } else {
                    "matches"
                }
            )
        };
        if report.total > items.len() {
            title.push_str(lang.text(" (first 100)", "（前 100 处）"));
        }
        title.push_str(&binary_note(&report, lang));
        let Some(key) = host::pick(&title, &items)? else {
            return Ok(None);
        };
        let hit = key
            .parse::<usize>()
            .ok()
            .and_then(|i| report.hits.get(i))
            .ok_or(Error::Stale)?;
        let Some(file) = hit.file else {
            return Ok(Some(lang.message(hit.issue).into()));
        };
        if !self.navigate {
            let button =
                NotificationAction::new(lang.text("Open permissions", "打开权限设置"), "review")
                    .argument("permissions");
            host::notify_with_actions(NotificationLevel::Info, TITLE, lang.text(
                "Allow project read access to jump from this list, or use the file links in Commit.",
                "允许读取项目即可从列表跳转，也可使用提交窗口中的文件链接。",
            ), &[button])?;
            return Ok(None);
        }
        let pos = if let Some(source) = hit.source {
            let text = ctx.project().and_then(|p| p.read_file(&file.path).ok());
            let Some(position) = text
                .as_deref()
                .and_then(|s| locate(s, source, hit.position))
            else {
                return Ok(Some(lang.text(
                    "Couldn’t locate this line in the working file. Check the selected diff in Commit.",
                    "无法在工作文件中找到此行。请检查提交窗口中的差异。",
                ).into()));
            };
            position
        } else {
            hit.position
        };
        host::open_location(&file.path, pos.line, pos.character)?;
        Ok(None)
    }
}

fn binary_note(report: &Report, lang: Language) -> String {
    match (report.binary, lang.zh) {
        (0, _) => String::new(),
        (n, true) => format!(" · {n} 个二进制文件仅检查文件名"),
        (n, false) => format!(" · Binary files checked by name only: {n}"),
    }
}

fn review_items(report: &Report, lang: Language, draft: &CommitDraft) -> Vec<PickItem> {
    // In a multi-root commit keep enough of the path to tell copies apart.
    let common = draft
        .changes
        .iter()
        .map(|file| Path::new(&file.repository))
        .reduce(|a, b| {
            a.ancestors()
                .find(|p| b.starts_with(p))
                .unwrap_or(Path::new(""))
        })
        .unwrap_or(Path::new(""));
    report
        .hits
        .iter()
        .enumerate()
        .map(|(i, hit)| {
            let (label, description) = file_label(hit, lang, common);
            PickItem::new(&i.to_string(), &label).description(&description)
        })
        .collect()
}

fn file_label(hit: &Hit, lang: Language, common: &Path) -> (String, String) {
    let reason = lang.reason(hit.issue);
    let description = lang.message(hit.issue);
    let Some(file) = hit.file else {
        return (reason.into(), description.into());
    };
    let path = Path::new(&file.path)
        .strip_prefix(common)
        .ok()
        .and_then(Path::to_str)
        .unwrap_or(&file.path);
    let path: String = path
        .chars()
        .map(|c| match c {
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
            c if c.is_control() => '�',
            c => c,
        })
        .collect();
    let line = if hit.source.is_some() {
        format!(":{}", hit.position.line + 1)
    } else {
        String::new()
    };
    let label = format!("{reason} · {path}{line}");
    // Both rows are searchable, but the IDE clips the right end. On a
    // deep path, keep the file and line in view above the full path.
    if label.encode_utf16().count() > 46
        && let Some((_, name)) = path.rsplit_once('/')
    {
        return (format!("{reason} · {name}{line}"), path);
    }
    (label, description.into())
}

// Excluded hunks above a finding can shift the working copy. Never guess between duplicates.
fn locate(text: &str, source: &str, expected: Position) -> Option<Position> {
    if text.lines().nth(expected.line as usize) == Some(source) {
        return Some(expected);
    }
    let mut lines = text.lines().enumerate().filter(|(_, s)| *s == source);
    let (line, _) = lines.next()?;
    lines
        .next()
        .is_none()
        .then_some(Position::new(line as u32, expected.character))
}
