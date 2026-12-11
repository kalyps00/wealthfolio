---
name: sync-upstream
description: >-
  Safely syncs upstream Wealthfolio changes into this private fork (upstream/main
  to main via fast-forward, then merge into custom). Use when the user asks to
  update from upstream, pull latest Wealthfolio releases, or resolve upstream
  merge conflicts.
---

# Sync Upstream Wealthfolio (`main` -> `custom`)

Follow these steps strictly in order to keep `main` a clean mirror of
`upstream/main` and preserve fork customizations on `custom`.

## 1. Pre-flight Checks

1. Verify the working tree is clean (`git status`) and that `upstream` points to
   `https://github.com/wealthfolio/wealthfolio.git` (`git remote -v`).
2. Ensure conflict memory is enabled so resolutions are reused on future syncs:
   ```bash
   git config rerere.enabled true
   ```
3. Never commit or merge custom code into `main`, and never `rebase` `custom`
   onto `main` (always use `merge`).

## 2. Fast-Forward `main` and Merge Into `custom`

```bash
git fetch upstream
git checkout main
git merge upstream/main --ff-only
git checkout custom
git merge main
```

If `git merge upstream/main --ff-only` fails, stop and inspect `git log main..upstream/main` and `git log upstream/main..main` — `main` has diverged and must be restored to match `upstream/main` before proceeding.

## 3. Resolving Merge Conflicts

1. Inspect conflicted files with `git diff --name-only --diff-filter=U`.
2. In upstream files, locate every `// [CUSTOM]` / `/* [CUSTOM] */` / `# [CUSTOM]` / `<!-- [CUSTOM] -->` marker and preserve the custom hook-in while taking upstream's surrounding changes.
3. Verify no upstream migration or `schema.rs` update collides with `custom_*` tables.
4. For lockfiles (`Cargo.lock`, `pnpm-lock.yaml`), prefer upstream's version and re-resolve if custom crates/packages were added.

## 4. Post-Merge Validation

Run focused checks before pushing `main` and `custom` to `origin`:

- `cargo check --locked -p wealthfolio-server`
- `pnpm check` (if frontend/TS files changed)
- Focused tests for any custom crates or touched features (against a local test SQLite DB, never production)
- Review `git status` and `git diff --stat` to confirm no unintended changes.
