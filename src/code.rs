use crate::scan::Issue;
use regex::Regex;
use std::sync::LazyLock;

static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    // SQL comments need a space here: `git merge --no-commit` is a command.
    Regex::new(
        r"(?i-u)(?:^|[ \t;}])(?://+|/\*+|\*+|#+|--+[ \t]|<!--|;)[ \t]*(@?no[-_]?commit|do not commit)\b",
    )
    .unwrap()
});

static JS_FOCUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x-u)^(?:it|test|describe|suite|context|specify)
        (?:\.(?:concurrent|serial|parallel|describe))*\.only(?:\.each)?[\x20\t]*[(`]",
    )
    .unwrap()
});

static GO_FOCUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?-u)^(?:var\s+_\s*=\s*)?(?:ginkgo\.)?(F(?:It|Describe|Context|When|Specify|Entry|DescribeTable))\s*\(").unwrap()
});

#[derive(Clone, Copy, PartialEq)]
enum Language {
    JavaScript,
    Python,
    Ruby,
    Rust,
    Go,
    Php,
    Dotnet,
    Cpp,
    Jvm,
    Dart,
    Elixir,
    Swift,
    Other,
}

pub(crate) struct Rules {
    lang: Language,
    test: bool,
    debug: bool,
    focus: bool,
}

impl Rules {
    pub(crate) fn new(path: &str, debug: bool, focus: bool) -> Self {
        let ext = path.rsplit('.').next().unwrap_or("");
        let lang = match ext {
            "js" | "jsx" | "ts" | "tsx" | "mjs" | "mts" | "cjs" | "cts" | "vue" | "svelte" => {
                Language::JavaScript
            }
            "py" | "pyw" => Language::Python,
            "rb" => Language::Ruby,
            "rs" => Language::Rust,
            "go" => Language::Go,
            "php" => Language::Php,
            "cs" | "fs" | "vb" => Language::Dotnet,
            "c" | "cc" | "cpp" | "h" | "hpp" => Language::Cpp,
            "java" | "kt" | "kts" => Language::Jvm,
            "dart" => Language::Dart,
            "ex" | "exs" => Language::Elixir,
            "swift" => Language::Swift,
            _ => Language::Other,
        };
        let test = path.ends_with("_test.go")
            || path.ends_with("_spec.rb")
            || path.contains(".test.")
            || path.contains(".spec.")
            || path
                .split('/')
                .any(|p| matches!(p, "test" | "tests" | "__tests__" | "spec"));
        Self {
            lang,
            test,
            debug,
            focus,
        }
    }

    pub(crate) fn find(&self, line: &str) -> Option<(Issue, usize)> {
        // A selected patch can contain just one side of a conflict. Separators
        // alone are also common in prose and generated files.
        if line.starts_with("<<<<<<< ") || line.starts_with(">>>>>>> ") {
            return Some((Issue::Conflict, 0));
        }
        if line.len() >= 8 && line.as_bytes().iter().any(|b| matches!(b, b'c' | b'C')) {
            if let Some(marker) = MARKER.captures(line) {
                return Some((Issue::Marker, marker.get(1)?.start()));
            }
            if matches!(line.trim(), "DO NOT COMMIT" | "@no-commit" | "NOCOMMIT") {
                return Some((Issue::Marker, line.len() - line.trim_start().len()));
            }
        }
        let s = line.trim_start();
        if s.is_empty() || s.starts_with("//") || s.starts_with('#') {
            return None;
        }
        let start = line.len() - s.len();
        if self.focus {
            if self.lang == Language::JavaScript && JS_FOCUS.is_match(s) {
                return Some((Issue::Focus, start + s.find(".only")?));
            }
            if self.test
                && self.lang == Language::Go
                && let Some(m) = GO_FOCUS.captures(s)
            {
                return Some((Issue::Focus, start + m.get(1)?.start()));
            }
            if self.test
                && matches!(self.lang, Language::JavaScript | Language::Ruby)
                && ["fit", "fdescribe", "fcontext"].iter().any(|name| {
                    s.strip_prefix(name).is_some_and(|rest| {
                        rest.trim_start().starts_with('(')
                            || (self.lang == Language::Ruby && rest.starts_with(' '))
                    })
                })
            {
                return Some((Issue::Focus, start));
            }
        }
        if !self.debug {
            return None;
        }
        let calls: &[&str] = match self.lang {
            Language::JavaScript => &["debugger"],
            Language::Python => &[
                "breakpoint",
                "pdb.set_trace",
                "ipdb.set_trace",
                "pytest.set_trace",
            ],
            Language::Ruby => &["binding.pry", "binding.break", "byebug"],
            Language::Rust => &["dbg!"],
            Language::Go => &["runtime.Breakpoint"],
            Language::Php => &["dd", "xdebug_break"],
            Language::Dotnet => &[
                "Debugger.Break",
                "Debugger.Launch",
                "System.Diagnostics.Debugger.Break",
            ],
            Language::Cpp => &["__debugbreak", "DebugBreak"],
            Language::Jvm => &["Debug.waitForDebugger", "android.os.Debug.waitForDebugger"],
            Language::Dart => &["debugger"],
            Language::Elixir => &["IEx.pry"],
            Language::Swift => &["raise"],
            Language::Other => return None,
        };
        for token in calls {
            for (i, _) in s.match_indices(token) {
                let before = s[..i].trim_end();
                let statement = before.is_empty()
                    || before.ends_with([';', '{'])
                    || (self.lang == Language::JavaScript
                        && before.ends_with(')')
                        && before
                            .strip_prefix("if")
                            .is_some_and(|rest| rest.trim_start().starts_with('(')))
                    || (self.lang == Language::Rust && before.ends_with('='))
                    || (self.lang == Language::Python && before.ends_with(':'));
                if !statement {
                    continue;
                }
                let after = s[i + token.len()..].trim_start();
                let matches = match self.lang {
                    Language::JavaScript => {
                        after.is_empty()
                            || after.starts_with([';', '}'])
                            || after.starts_with("//")
                            || after.starts_with("/*")
                    }
                    Language::Ruby => after.is_empty() || after.starts_with([';', '(', '#']),
                    Language::Swift => after.starts_with("(SIGTRAP)"),
                    _ => after.starts_with('('),
                };
                if matches {
                    return Some((Issue::Debug, start + i));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_breakpoints_across_runtimes() {
        for (path, line) in [
            ("app.ts", "if (bad) { debugger; }"),
            ("app.ts", "const debuggerState = {}; debugger;"),
            ("app.js", "if (tracing) debugger;"),
            ("x.svelte", "  debugger // temporary"),
            ("main.py", "import pdb; pdb.set_trace()"),
            ("main.py", "if check: breakpoint()"),
            ("main.py", "  ipdb.set_trace()"),
            ("app.rb", "binding.pry"),
            ("app.rb", "byebug"),
            ("lib.rs", "let data = dbg!(result);"),
            ("cmd/main.go", "runtime.Breakpoint()"),
            ("index.php", "dd($obj);"),
            ("App.cs", "System.Diagnostics.Debugger.Break();"),
            ("a.cpp", "__debugbreak();"),
            ("MainActivity.kt", "android.os.Debug.waitForDebugger()"),
            ("Main.java", "Debug.waitForDebugger();"),
            ("app.dart", "debugger();"),
            ("lib/tracing.ex", "  IEx.pry()"),
            ("app.swift", "  raise(SIGTRAP)"),
            ("src/App.tsx", "if (show) {debugger /* TODO */}"),
        ] {
            assert_eq!(
                Rules::new(path, true, true).find(line).unwrap().0,
                Issue::Debug,
                "{line}"
            );
            assert_eq!(Rules::new(path, false, true).find(line), None);
        }
    }

    #[test]
    fn catches_focused_suites_and_tests() {
        for (path, line) in [
            ("sample.ts", "it.only('one', () => {})"),
            ("suite.mjs", "describe.only.each([1, 2])"),
            ("suite.tsx", "test.describe.only('login', () => {})"),
            (
                "e2e/login.spec.ts",
                "test.describe.serial.only('login', () => {})",
            ),
            ("test/api.test.js", "  describe.only.each([0])('login', fn)"),
            ("suite.spec.js", "  fit('one', action)"),
            ("spec/auth_spec.rb", "fcontext 'auth' do"),
            ("api_test.go", "var _ = ginkgo.FDescribe(\"one\", func() {"),
        ] {
            assert_eq!(
                Rules::new(path, true, true).find(line).unwrap().0,
                Issue::Focus,
                "{line}"
            );
            assert_eq!(Rules::new(path, true, false).find(line), None);
        }
    }

    #[test]
    fn ignores_routine_code_and_examples() {
        for (path, line) in [
            ("log.js", "console.log('hello');"),
            ("app.ts", "const text = \"debugger;\""),
            ("app.ts", "debuggerClient.start()"),
            ("spec.ts", "  // test.only('example')"),
            ("math.ts", "fit(model)"),
            ("auth.py", "# breakpoint()"),
            ("app.rb", "binding.prying"),
            ("app.php", "add($user);"),
            ("app.md", "breakpoint()"),
            ("app.md", "Use `it.only()` to run a test."),
            ("data.json", r#""example": "DO NOT COMMIT""#),
            ("app.java", "System.out.println(id);"),
            ("app.swift", "raise(SIGTERM)"),
            ("app.swift", "let name = \"raise(SIGTRAP)\""),
            ("lib/tracing.ex", "# IEx.pry()"),
            ("app.dart", "debuggerEnabled = true;"),
            (
                "scripts/publish.sh",
                "git diff-tree --no-commit-id --name-only -r HEAD",
            ),
            ("release.sh", "git merge --no-commit --no-ff branch"),
            (
                "readme.md",
                "Run git cherry-pick --no-commit to inspect the diff.",
            ),
        ] {
            assert_eq!(Rules::new(path, true, true).find(line), None, "{line}");
        }
    }

    #[test]
    fn recognizes_deliberate_markers_without_a_language_server() {
        let r = Rules::new("x.txt", false, false);
        for line in [
            "# DO NOT COMMIT: local override",
            "  <!-- @no-commit -->",
            "x(); // NOCOMMIT",
            "x();// @no-commit",
            "x();/* DO NOT COMMIT */",
            "/* no_commit */",
            "-- do not commit",
            "DO NOT COMMIT",
        ] {
            assert_eq!(r.find(line).unwrap().0, Issue::Marker, "{line}");
        }
        assert_eq!(r.find("// Do not commitXYZ"), None);
    }
}
