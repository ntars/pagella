## Change description

<!-- What this change does, and the related issue number (e.g. Closes #12). -->

## Change type

- [ ] Feature (`feat`)
- [ ] Fix (`fix`)
- [ ] Documentation (`docs`)
- [ ] Refactor (`refactor`)
- [ ] Test (`test`)
- [ ] Benchmark (`bench`)
- [ ] Build / CI / chore (`build`, `ci`, `chore`)

## Self-check list

- [ ] Local build passes (`cargo build --workspace`)
- [ ] Related tests pass and new features include tests (`cargo test --workspace`)
- [ ] Formatting and lint pass (`make ci`)
- [ ] Benchmark added or updated when a capability changes; scores recorded in `bench/README.md`
- [ ] Dependencies respect the license allowlist (`make deny`); `THIRD-PARTY.md` updated if dependencies changed
- [ ] Commit messages follow Conventional Commits (`<type>(<scope>): <subject>`)
- [ ] Documentation updated in the same change (README, README.zh-CN.md, `CHANGELOG.md` under `[Unreleased]`, API docs)
- [ ] No secrets, private data, or large files introduced

## Breaking changes

<!-- Write "None" if there are none. Otherwise describe the break and the migration path. -->

None

## Related documentation

- [ ] `README.md` and `README.zh-CN.md` updated together (or confirmed not affected)
- [ ] `CHANGELOG.md` updated
- [ ] `docs/api.md` updated (or confirmed not affected)
