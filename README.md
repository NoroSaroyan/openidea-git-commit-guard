# Git Commit Guard for OpenIDEA

Catch a private `.env`, a token pasted into a commit message or a test left on `.only` before you commit. The check runs locally on the files **and individual lines** you include in OpenIDEA’s Commit window.

<img src="docs/screenshots/commit-light.png" width="395" alt="The Commit window warns about a private .env and a focused test, with links to both files.">

## Try it in a minute

1. In **Settings → Plugins → Available**, search for **Git Commit Guard**. To install directly, download the signed package and checksum for [OpenIDEA 0.1.63](https://github.com/NoroSaroyan/openidea-git-commit-guard/releases/tag/v0.1.1) or [0.1.62](https://github.com/NoroSaroyan/openidea-git-commit-guard/releases/tag/v0.1.0), verify the SHA-256 and choose **Settings → Plugins → ⚙ → Install Plugin from Package File…**.
2. In a trusted Git project, add `// @no-commit` to a source file. In **Commit**, select the added line. **OpenIDEA runs Save All** to prepare the diff, even for a manual review.
3. Click the shield above the message or choose **Tools → Git Commit Guard: Check Selected Changes**. Filter results by rule, file or folder. Press Enter to open a matching line with optional project read access. Without it, the **Open permissions** button takes you to the relevant setting.
4. Exclude the test line and check again. A notification summarizes a clean review. Remove the trial comment. No commit is needed.

**Git Commit Guard** also runs automatically under **Commit Options**. A finding pauses the commit. Click the file link, exclude that change, or choose **Commit Anyway** after review. Clear the checkbox to keep just the manual action.

## What triggers a warning?

| Check | Examples |
| --- | --- |
| Possible credentials | Private key headers, common GitHub, GitLab, Google, Stripe, Shopify, Slack, npm and PyPI tokens, AWS access key IDs, authorization headers, webhook URLs, signed cloud links, connection passwords and likely credentials assigned to sensitive names. |
| New local files | `.env`, `.env.local`, production variants, private key stores, Terraform state, `.aws/credentials`, `.docker/config.json`, shell histories, `.idea/workspace.xml` and `local.properties`. Renames and copies count. Templates such as `.env.example` still get a content check. |
| Generated folders | One warning per newly selected dependency or cache tree, including `node_modules`, `.venv`, `__pycache__`, `.gradle`, `.terraform` and `.dart_tool`. Each selected addition still gets a content check. Files in `vendor`, `dist` and `build` are allowed. |
| Conflicts and hidden controls | Git conflict markers and literal text direction overrides in additions, new paths or the commit message. Ordinary right-to-left text is fine. |
| Breakpoints | `debugger`, Python `breakpoint()` and `pdb.set_trace()`, Ruby `binding.pry`, Rust `dbg!`, PHP `dd()`, Go `runtime.Breakpoint()`, .NET `Debugger.Break()` and C++ `__debugbreak()`. Routine logging is allowed. |
| Focused tests | JavaScript and TypeScript `.only` calls, focused Jasmine and RSpec tests, and Ginkgo `FDescribe`, `FIt` and related declarations. |
| Explicit reminders | A comment starting with `@no-commit`, `NOCOMMIT` or `DO NOT COMMIT`. |

Under **Settings → Plugins → Git Commit Guard**, use **Files and folders to keep local** for paths you edit regularly, including files Git already tracks. Enter case-sensitive paths relative to each Git root, separated by commas. For example, `config/dev.yml, scratch/` covers a single file and everything in `scratch/`. The trailing slash matters. You can adjust the local file, literal credential, breakpoint and focused test checks per project.

<img src="docs/screenshots/review-dark.png" width="421" alt="A searchable review lists the rule, file and line for each of four findings.">

## Boundaries and privacy

- **`vcs.read`** gives the plugin the pending message, paths and selected changes. OpenIDEA requests Save All before preparing the diff. Git Commit Guard never stages, edits or commits files. It requests no network, process, clipboard, telemetry or persistent storage access. Warnings omit matched values; locations show file names and positions.
- **`project.read` (optional)** lets the manual picker open a result. For a line match, it checks that file for the selected text and accounts for earlier excluded edits. If the line moved and there are multiple possible matches, inspect the diff instead. Native Commit links use the selected version’s line numbers, which can differ from the working file after partial staging.
- Checks inspect additions against `HEAD` and the commit message. Deleted files, removed lines and unchanged context are skipped. Amend does not rescan the prior commit. Binary files are checked by name only. The IDE caps the combined patch at **1 MiB**; incomplete patches produce a warning. A review shows one content finding per added line, prioritizing credentials, with up to 10 findings in Commit and 100 in the picker.
- These are pattern checks. Unfamiliar, encoded or split credentials, multiline expressions and unusual syntax can be missed; examples can trigger warnings. Keep repository and CI protections in place. Command-line and other clients’ commits are outside the plugin. If a real secret has already been shared, revoke or rotate it.

## Build and verification

The SDK is pinned to [OpenIDEA v0.1.62](https://github.com/l0ng-ai/openidea/tree/v0.1.62). Use a **disposable** checkout of that tag or [v0.1.63](https://github.com/l0ng-ai/openidea/tree/v0.1.63). Run from this repository with Git, Rustup, Node 24 and pnpm 11.21.0:

```sh
export OPENIDEA_SOURCE=/absolute/path/to/openidea-v0.1.62
rustup toolchain install 1.95.0 --profile minimal --component clippy,rustfmt --target wasm32-wasip2
rustup toolchain install 1.98.0 --profile minimal
CARGO_PROFILE_DEV_DEBUG=0 cargo +1.98.0 build --locked --manifest-path "$OPENIDEA_SOURCE/Cargo.toml" -p ide-host --bin openidea-plugin
pnpm --dir "$OPENIDEA_SOURCE" install --frozen-lockfile
RUSTUP_TOOLCHAIN=1.95.0 OPENIDEA_TYPECHECK=1 GUARD_UI=1 sh tests/verify.sh
```

`cargo test --locked` runs the rules and SDK mock tests. Full verification adds formatting, Clippy, release packaging, package validation and real host checks with temporary Git repositories. The UI tests use the packaged contributions and results in OpenIDEA’s workbench, including partial selections, Save All, the shield, the review picker and localization. The test scripts temporarily add test files to the host checkout and remove them on exit.

`dist/unsigned/` contains the API 1.25 package and SHA-256. To check the same file against the other host, switch `OPENIDEA_SOURCE` to its prepared checkout and run `sh tests/host.sh` followed by `OPENIDEA_TYPECHECK=1 sh tests/menu.sh`.

**Release builds:** Tag `v0.1.0` uses the output of `tests/verify.sh` (API 1.25). For `v0.1.1`, use the v0.1.63 host and run `sh tests/gallery.sh` after verification. It sets the API requirement to 1.26 and adds the localized screenshots from `docs/gallery.toml`. The archive to sign is in `dist/gallery/`. Both public releases run the same checks. Local builds are unsigned.

[OpenIDEA commit API](https://github.com/l0ng-ai/openidea/blob/v0.1.62/plugins/README.md#commits) · [License](LICENSE) · [Third-party notices](NOTICE)
