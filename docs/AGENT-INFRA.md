# Agent infrastructure

Adapted from `~/rice`'s agent setup. The **project state that must survive** is
committed (`AGENTS.md`, `docs/`); the executable agent brain (skills, subagent,
commands, OpenCode shims, permissions) is local-only and gitignored, with this
file as the committed map so it can be audited or rebuilt.

A fresh session gets `AGENTS.md` injected automatically. `AGENTS.md` routes to
`docs/PROGRESS.md`, `docs/DECISIONS.md`, `docs/ARCHITECTURE.md` and the local
skills under `.agents/skills/`.

## Why two directories

- `.agents/skills/` is the native OpenCode project-skill discovery root.
- `.agents/agents/` and `.agents/commands/` are not discovered from `.agents/`;
  OpenCode reads `.opencode/agents/` and `.opencode/commands/`.
  `scripts/agents-link.sh` creates relative symlinks there (`--copy` fallback;
  `--force` replaces real directories).

## Layout

```text
.agents/                              # local-only, gitignored
├── skills/
│   ├── daw/SKILL.md                  # start here: map, invariants, routing
│   ├── daw-ui/SKILL.md               # GPUI view/input/modals/themes
│   ├── daw-dsp/SKILL.md              # model/audio/DSP/export/import
│   └── daw-verify/
│       ├── SKILL.md                  # test/build/infra/Xvfb/git procedure
│       └── references/
│           ├── xvfb-testing.md       # isolated UI test recipe
│           ├── xtest2.py             # XTest helper for isolated Xvfb :99
│           └── xdnd_test.py          # simulated Dolphin/X11 file drop
├── agents/
│   └── daw-reviewer.md               # read-only subagent diff reviewer
└── commands/
    ├── verify.md                     # /verify: test + build + infra checks
    └── handoff.md                    # /handoff: update PROGRESS/DECISIONS
.opencode/                            # local-only, gitignored
├── opencode.jsonc                    # permissions (sensitive reads denied)
├── agents -> ../.agents/agents
└── commands -> ../.agents/commands
scripts/
├── agents-link.sh                    # local-only, gitignored, executable
└── agents-check.sh                   # committed 8-section meta-test
docs/                                 # committed
├── ARCHITECTURE.md                   # deep code map (always true for current HEAD)
├── PROGRESS.md                       # shipped ledger + latest handoff + evidence
├── DECISIONS.md                      # append-only user/product decisions
└── AGENT-INFRA.md                    # this file
AGENTS.md                             # committed, auto-injected contract/routing
```

## Skills

| ID | Use when |
|---|---|
| `daw` | start of any task; repo map, invariants, routing, current-state pointers |
| `daw-ui` | `src/ui.rs`: GPUI layout, input/key precedence, modals, browsers, inspector cards, themes |
| `daw-dsp` | `model.rs`, `dsp.rs`, `audio.rs`, `export.rs`, `import.rs`: effects, transposition, scale detection, storage shape |
| `daw-verify` | after any edit before claiming done: tests, release build, isolated Xvfb, live-instance safety, git handoff |

## Subagents

| Agent | Mode | Can write | Purpose |
|---|---|---|---|
| `daw-reviewer` | subagent | no | severity-ordered diff review against DAW invariants |

## Commands

| Command | Agent | Purpose |
|---|---|---|
| `/verify` | build | read-only tests + release build + infra check + git status report |
| `/handoff` | build | append session state/evidence to `docs/PROGRESS.md` and decisions to `docs/DECISIONS.md` |

## Load order

1. `AGENTS.md` (always injected): contract, invariants, routing table.
2. The routed skill: procedure + checklist + stop conditions.
3. Skill references: only when the procedure says so.
4. `docs/ARCHITECTURE.md` for deep plumbing; `docs/PROGRESS.md` for current
   verified state; `docs/DECISIONS.md` for user decisions that must not be undone.

If `.agents/` is absent (fresh clone), the committed `AGENTS.md` + `docs/` still
carry the architecture, current state and decisions. Rebuild the local brain from
this file when needed.

## Meta-test

```bash
cd ~/Projects/daw
bash scripts/agents-link.sh
bash scripts/agents-check.sh
```

`agents-check.sh` checks: required `SKILL.md` files exist with frontmatter and a
`description: Use …` line; each skill ≤ 150 lines; `AGENTS.md` routes to every
skill and is ≤ 140 lines; every `references/…` target exists; required committed
docs exist; `.opencode/opencode.jsonc` parses; `.opencode/agents` and
`.opencode/commands` exist and `agents-link.sh` is idempotent; shell syntax for
all repo scripts. Exit 0 = infra sound.

Prove discovery in a real session (optional):

```bash
opencode run --agent build "Use the skill tool to load daw and reply with its first heading."
opencode run --agent daw-reviewer "Review the working tree and report findings."
```

If `.opencode/agents` is not followed, run `scripts/agents-link.sh --copy`.

## Permissions

`.opencode/opencode.jsonc` allows normal work, denies reads of `~/.ssh`,
`~/.gnupg`, `~/.aws`, `~/.config/gh`, and asks before `sudo`, `dd`, `mkfs*`, and
`git push*`. Subagents have tighter deny-by-default rules in
`.agents/agents/daw-reviewer.md`.

## Recovering a deleted local brain

The skills/agents/commands are local prose. Recreate `.agents/` from the tables
and conventions in this file (the committed docs describe the exact procedures),
then run:

```bash
bash scripts/agents-link.sh
bash scripts/agents-check.sh
```

Local-only paths are listed in `.gitignore`: `.agents/`, `.opencode/`, and
`scripts/agents-link.sh`. Do not commit personal agent files; the committed state
is `AGENTS.md`, `docs/`, and `scripts/agents-check.sh`.
