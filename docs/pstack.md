# Pstack in Latech

[AGENTS.md](../AGENTS.md) requires pstack for work in Latech. Codex and Cursor
can discover the 58 project skills under `.agents/skills/`.
From a new session in Latech, use `$poteto-mode <task>` to start a workflow,
`$poteto-help` for usage, or `$setup-pstack` to configure model roles.
Other clients can use their native skill loader with the canonical directory.

## Latech collaboration

Follow the [standing project instructions](../AGENTS.md#standing-project-preferences)
and [worker settings](../.agents/pstack/preferences.md#worker-settings).
When resuming, check which of the three slots are occupied before assigning
new work. Keep each worker on a separate task while the coordinator verifies
and integrates completed changes.

The [client adapter](../.agents/pstack/harnesses.md) maps skill workflows to
the active client. The [model policy](../.agents/pstack/models.md) resolves
role choices from the [bundled preferences](../.agents/pstack/preferences.md),
personal overrides, and task-specific instructions. Use the
[setup steps](../.agents/pstack/setup.md) to update shared preferences.

## Optional tools

Install the PR watcher and orchestration CLI dependency from the repository
root, then check the entry points with Bun.

```sh
npm install --ignore-scripts --no-package-lock --omit=dev --prefix .agents/skills/poteto-mode/scripts
bun --no-install .agents/skills/poteto-mode/scripts/watch-pr/watch-pr --help
bun --no-install .agents/skills/poteto-mode/scripts/orch/orch.ts --help
```

Use `npm.cmd` in PowerShell if execution policy blocks `npm.ps1`.
The watcher needs an authenticated `gh` CLI when reading a GitHub pull request.
The plan checker runs with `node .agents/skills/poteto-mode/scripts/check-plan.mjs <plan.md>`.
The worktree audit and decision log helpers need Bash.

Run [Statechart](../.agents/skills/statechart/SKILL.md) on a POSIX host such
as WSL, with Node 24, Bun, or Deno.

```sh
.agents/skills/statechart/scripts/statechart /absolute/path/Model.tla
```

Supply Java and TLC via `mise`, or set `JAVA` and `TLA2TOOLS` to existing
Java and `tla2tools.jar` paths. See the [rendering guide](../.agents/skills/statechart/references/render.md)
for optional SVG output.

## Source and licenses

The project skills are from [Quieter at `1b57c4bd`](https://github.com/quieter-email/quieter/tree/1b57c4bd8337456bdfaea9e079049410bea83d65).
Quieter adapted Lauren Tan’s pstack 0.15.34 from the [standalone mirror at `37d989ca`](https://github.com/backnotprop/pstack/tree/37d989cabf310ea2d7631f1d006117ca4cc8a799).
[`skills-lock.json`](../skills-lock.json) records the mirror revision and hashes
for the 58 skills. Latech adapts the client-loading notes and uses `node`
directly for the plan checker.

The [pstack MIT notice](../.agents/skills/pstack-LICENSE.txt) and
[Quieter MIT notice](../.agents/pstack/QUIETER-LICENSE.txt) accompany the
imported files.
