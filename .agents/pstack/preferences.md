# Latech model preferences

These repository defaults apply on every machine. Read them through [the model policy](models.md) and [the client adapter](harnesses.md). Explicit task choices and personal overrides take precedence.

The release preference is `follow-family`. Follow verified successors within each approved model series and existing access tier. Exact task choices and persistent version pins remain available. Inherit native reasoning effort and speed except where a role specifies guidance below.

## Worker settings

Follow the [standing project instructions](../../AGENTS.md#standing-project-preferences)
on every start and resume. Astra coordinates three Neon worker slots. All
delegated worker roles in [setup](setup.md) use the same Neon settings,
including reviewers, verifiers and retries.

| T3 Code role | Provider | Model | Reasoning effort | Speed |
| --- | --- | --- | --- | --- |
| All three workers | `antigravity` | `gemini-4-neon` | `high` | Inherit |

Confirm the model through the [client adapter](harnesses.md). Pass
`thought_level` separately (`high` is the provider default). The limits
on optional expert consultations do not apply to these workers. Count
reviewers and verifiers within the three slots.

Rate-limit fallback is disabled. Use Neon exclusively for every worker
assignment. Do not start or fall back to Astra or any other model for
worker roles. If Neon is unavailable, report the blocked assignment and
leave the slot open. These settings override the generic fallback and
review panel defaults in every client.

## Change these preferences

Update this file to change the shared model series, cross-provider routing, fallback choices, consultation limits, or release preferences. For a role-specific exception, add its existing `<role>: <value>` line under a section for that harness, with any pin, effort, or speed preference beside it. An explicit `inherit-parent` override keeps that role inherited.

Resolve current IDs and machine-specific OpenCode agent names locally. Do not rewrite this file during routine discovery or copy a machine's authentication state into it. Use `setup-pstack` when changing preferences, rather than editing bundled skill instructions.
