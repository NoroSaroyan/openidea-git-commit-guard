use crate::{code, diff, secrets};
use openidea_plugin::{CommitChange, CommitDraft, Position, host};
use std::collections::HashSet;

pub(crate) struct Options {
    local_files: bool,
    protected: HashSet<String>,
    literal_secrets: bool,
    debuggers: bool,
    focused_tests: bool,
}

impl Options {
    pub fn load() -> Self {
        let paths = host::setting_string("protectedPaths").unwrap_or_default();
        Self {
            local_files: host::setting_bool("localFiles").unwrap_or(true),
            protected: paths
                .split(',')
                .map(|s| {
                    s.trim()
                        .replace('\\', "/")
                        .trim_start_matches("./")
                        .to_owned()
                })
                .filter(|s| !s.is_empty())
                .collect(),
            literal_secrets: host::setting_bool("literalSecrets").unwrap_or(true),
            debuggers: host::setting_bool("debuggers").unwrap_or(true),
            focused_tests: host::setting_bool("focusedTests").unwrap_or(true),
        }
    }

    fn protects(&self, path: &str) -> bool {
        // A trailing slash opts into a subtree. Match only whole directory
        // names relative to the Git root, including the old side of a rename.
        !self.protected.is_empty()
            && (self.protected.contains(path)
                || path
                    .match_indices('/')
                    .any(|(i, _)| self.protected.contains(&path[..=i])))
    }
}

// Higher-risk findings come first even if the draft has hundreds of debug statements.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Issue {
    Message,
    MessageDirection,
    PrivateKey,
    Token,
    AccessId,
    Url,
    Literal,
    FileDirection,
    Direction,
    Protected,
    CredentialsFile,
    Environment,
    Local,
    Generated,
    Conflict,
    Marker,
    Focus,
    Debug,
}

// Only literal left/right overrides can force surrounding text to appear in
// reverse order. Ordinary RTL text, isolates and escaped examples are fine.
pub(crate) fn direction_override(text: &str) -> Option<usize> {
    text.find(['\u{202d}', '\u{202e}'])
}

pub(crate) struct Hit<'a> {
    pub issue: Issue,
    pub file: Option<&'a CommitChange>,
    pub position: Position,
    // Borrowed only for relocating a selected line in the working copy. Never displayed.
    pub source: Option<&'a str>,
}

const LIMIT: usize = 100;

#[derive(Default)]
pub(crate) struct Report<'a> {
    pub hits: Vec<Hit<'a>>,
    pub total: usize,
    pub added: usize,
    pub binary: usize,
    pub incomplete: usize,
}

impl<'a> Report<'a> {
    fn push(&mut self, hit: Hit<'a>) {
        self.total += 1;
        let at = self.hits.partition_point(|h| h.issue <= hit.issue);
        if at < LIMIT {
            self.hits.insert(at, hit);
            self.hits.truncate(LIMIT);
        }
    }
}

fn relative(file: &CommitChange) -> &str {
    in_repository(&file.repository, &file.path).unwrap_or(&file.path)
}

fn in_repository<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    path.strip_prefix(root.trim_end_matches('/'))?
        .strip_prefix('/')
}

fn local_file(path: &str, name: &str) -> Option<Issue> {
    if matches!(
        name,
        ".env"
            | ".env.local"
            | ".env.prod"
            | ".env.production"
            | ".env.staging"
            | ".env.secrets"
            | ".env.private"
    ) || (name.starts_with(".env.") && name.ends_with(".local"))
    {
        return Some(Issue::Environment);
    }
    let matches_path = |suffix: &str| {
        path.strip_suffix(suffix)
            .is_some_and(|parent| parent.is_empty() || parent.ends_with('/'))
    };
    if matches!(
        name,
        "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
            | "id_ecdsa_sk"
            | "id_ed25519_sk"
            | ".netrc"
            | "_netrc"
            | ".git-credentials"
    ) || matches!(
        name.rsplit_once('.').map(|(_, ext)| ext),
        Some("p12" | "pfx" | "keystore" | "jks" | "tfstate")
    ) || name.ends_with(".tfstate.backup")
        || matches_path(".aws/credentials")
        || matches_path(".config/gh/hosts.yml")
        || matches_path(".config/gcloud/application_default_credentials.json")
        || matches_path(".docker/config.json")
        || matches_path(".terraform.d/credentials.tfrc.json")
        || matches_path(".kube/config")
    {
        return Some(Issue::CredentialsFile);
    }
    if matches!(
        name,
        ".ds_store" | "thumbs.db" | "local.properties" | ".zsh_history" | ".bash_history"
    ) || matches_path(".idea/workspace.xml")
    {
        return Some(Issue::Local);
    }
    None
}

// Only high-confidence machine-generated directories. Projects commonly
// track build/, dist/ or vendor/. Group nested dependencies by the outer tree.
fn generated_folder(path: &str) -> Option<&str> {
    let mut start = 0;
    for (end, _) in path.match_indices('/') {
        if matches!(
            &path[start..end],
            "node_modules"
                | ".venv"
                | "__pycache__"
                | ".gradle"
                | ".terraform"
                | ".pytest_cache"
                | ".ruff_cache"
                | ".mypy_cache"
                | ".dart_tool"
        ) {
            return Some(&path[..end]);
        }
        start = end + 1;
    }
    None
}

fn bare_values(name: &str) -> bool {
    name == ".env"
        || name.starts_with(".env.")
        || matches!(name, ".npmrc" | ".pypirc" | "credentials")
        || matches!(
            name.rsplit_once('.').map(|(_, ext)| ext),
            Some(
                "yaml"
                    | "yml"
                    | "env"
                    | "properties"
                    | "ini"
                    | "conf"
                    | "cfg"
                    | "sh"
                    | "bash"
                    | "zsh"
            )
        )
}

pub(crate) fn scan<'a>(draft: &'a CommitDraft, options: &Options) -> Report<'a> {
    let mut report = Report::default();
    let message_issue = if draft
        .message
        .lines()
        .any(|s| secrets::find(s, options.literal_secrets, s.contains('=')).is_some())
    {
        Some(Issue::Message)
    } else {
        direction_override(&draft.message).map(|_| Issue::MessageDirection)
    };
    if let Some(issue) = message_issue {
        report.push(Hit {
            issue,
            file: None,
            position: Position::default(),
            source: None,
        });
    }
    let mut generated = HashSet::new();
    for file in &draft.changes {
        if file.status == "deleted" {
            continue;
        }
        let path = relative(file);
        let lower = path.to_ascii_lowercase();
        let name = lower.rsplit('/').next().unwrap_or("");
        let protected_before = file
            .old_path
            .as_deref()
            .and_then(|old| in_repository(&file.repository, old))
            .is_some_and(|old| options.protects(old));
        let new_path = matches!(file.status.as_str(), "added" | "renamed" | "copied");
        let file_issue = if new_path && direction_override(path).is_some() {
            Some(Issue::FileDirection)
        } else if options.protects(path) || protected_before {
            Some(Issue::Protected)
        } else if options.local_files && new_path {
            local_file(&lower, name).or_else(|| {
                if matches!(name, ".gitignore" | ".gitkeep" | ".keep") {
                    return None;
                }
                let folder = generated_folder(path)?;
                generated
                    .insert((&file.repository, folder))
                    .then_some(Issue::Generated)
            })
        } else {
            None
        };
        if let Some(issue) = file_issue {
            report.push(Hit {
                issue,
                file: Some(file),
                position: Position::default(),
                source: None,
            });
        }
        let Some(patch) = &file.diff else {
            if file.truncated {
                report.incomplete += 1;
            } else {
                report.binary += 1;
            }
            continue;
        };
        let bare = bare_values(name);
        let container = name
            .split('.')
            .any(|part| matches!(part, "dockerfile" | "containerfile"));
        let code = code::Rules::new(&lower, options.debuggers, options.focused_tests);
        let mut warned_conflict = false;
        let result = diff::additions(patch, |line, text| {
            report.added += 1;
            let build_arg = container
                && text.trim_start().get(..4).is_some_and(|s| {
                    s.eq_ignore_ascii_case("ENV ") || s.eq_ignore_ascii_case("ARG ")
                });
            if let Some((issue, offset)) =
                secrets::find(text, options.literal_secrets, bare || build_arg)
                    .or_else(|| direction_override(text).map(|offset| (Issue::Direction, offset)))
                    .or_else(|| code.find(text))
            {
                if issue == Issue::Conflict {
                    if warned_conflict {
                        return;
                    }
                    warned_conflict = true;
                }
                report.push(Hit {
                    issue,
                    file: Some(file),
                    position: Position::new(line, text[..offset].encode_utf16().count() as u32),
                    source: Some(text),
                });
            }
        });
        if file.truncated || result.is_err() {
            report.incomplete += 1;
        }
    }
    report
}
