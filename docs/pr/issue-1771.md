# Remove committed agent tool state and ignore those paths (#1771)

## Summary
A large Cursor continual-learning index containing a contributor's local
filesystem paths, plus other agent state, was committed. Agent hook directories
are a known malware vector and should never be versioned. These files are
untracked and their paths are now ignored.

## Changes
- `git rm --cached` on `.cursor/hooks/state/continual-learning-index.json`,
  `.cursor/hooks/state/continual-learning.json` and `.codex` (working copies are
  left untouched).
- `.gitignore`: added `.cursor/hooks/`, `.cursor/hooks.json`, `.codex` and
  `.windsurf/` alongside the existing `.claude/` entry.

## Acceptance criteria
- [x] `git ls-files .cursor .codex` returns nothing (verified locally).
- [x] `.gitignore` covers the paths.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] CI green — not run here; no source code changed.

## Validation
`git ls-files .cursor .codex` — empty output.

closes #1771
