<!-- agent-ask v1 -->
# Answered questions

Questions the user already answered in this project, oldest first. Reuse these answers
instead of asking again; ask again only when an answer may be stale. Maintained by
`agent-ask`; hand edits are kept.

## How should the GitHub repository for agent-ask be set up?
- Asked: 2026-11-30 by omp
- Options: Private, named agent-ask · Public, named agent-ask · Public, named project-session-plan
- Checked: no gh CLI and no token in this shell, so I cannot create the repo; SSH works as benjaminjamesxyz; neither agent-ask nor project-session-plan exists on GitHub yet
- Why: a public repo is hard to reverse, and the name is what people clone
- Recommend: Private, named agent-ask
- Answer: Public, named agent-ask

## Which license should agent-ask carry for its first public release?
- Asked: 2026-11-30 by omp
- Options: GPL-2.0, same as handoff · MIT · Apache-2.0 · Release without a license file
- Checked: the repo is public and the release workflow packs LICENSE into every tarball; handoff is GPL-2.0; Cargo.toml has no license field
- Why: a release without a license keeps all rights with you and forbids redistribution, and relicensing later does not reach artifacts already downloaded
- Recommend: GPL-2.0, same as handoff
- Answer: GPL-2.0, same as handoff
