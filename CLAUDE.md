# Agent rules

## Worktrees: only inside this repo (owner rule, 2026-12-29)

Create a git worktree only at `<repo>/.worktrees/<name>` (gitignored). Never beside the repo, in `~/Workspace/.wt`, in `.kiro-jobs` or in any other folder outside the project. This applies to Claude, subagents, workflows and kiro.

Once its work is on `main`, delete it with `git worktree remove .worktrees/<name>`, without `--force`. Claude agents still work in the normal checkout: no `isolation: "worktree"`.
