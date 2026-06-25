# AGENTS.md

Before making implementation changes, read and follow the repo-wide
[`CODING_STANDARDS.md`](./CODING_STANDARDS.md).

The translation layer under `src/sdk/` is the core of the gateway and is
required to stay **100% statically typed** — no `serde_json::Value` or other
untyped JSON escape hatches outside the allow-listed `src/sdk/types.rs`
module. See the "Core SDK typing" section in `CODING_STANDARDS.md`. CI runs
`scripts/check_sdk_typing.py` to enforce this.

## First-time setup

Run once after cloning to activate the committed git hooks:

```bash
git config core.hooksPath .githooks
```

The pre-commit hook keeps `model_prices_backup.json` in sync with the
upstream litellm JSON on every commit. It warns and skips silently if
the network is unavailable — it never blocks a commit.
