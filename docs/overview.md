# Git Commit Guard

Catch a private `.env`, a token in your commit message or a forgotten `test.only` before it enters Git history.

**Click the shield above your commit message** to review your selection. The same check runs when you commit. Follow a file link to fix the issue, exclude the change or choose **Commit Anyway** after review. To run checks manually only, clear **Git Commit Guard** in **Commit Options**.

- **Secrets:** private key headers, common tokens, authorization headers, webhook URLs and likely hardcoded passwords. Warnings leave out matched values.
- **Local files:** new environment files, private key stores and machine settings. Generated folders such as `node_modules` and `.venv` get one warning per folder. In Settings, protect tracked files and folders too, for example `config/dev.yml, scratch/`.
- **Unfinished work:** merge conflict markers, breakpoints, focused tests and comments marked `@no-commit` or `DO NOT COMMIT`. The check also flags hidden text direction overrides. Ordinary logs are fine.

Filter manual results by rule, file or folder. Optional project read access lets you jump to the matching line in your working copy.

OpenIDEA runs **Save All** before preparing the diff, even for a manual review. The plugin checks only the commit message, selected file names and added lines, including partial commits. Checks run locally without network access, external scanners or plugin storage.

Binary contents are skipped. The IDE limits the diff to 1 MiB. An incomplete diff triggers a warning. These checks can miss secrets and only cover commits made in OpenIDEA.
