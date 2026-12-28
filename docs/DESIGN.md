# Design

How culm works and what is left to build. Replaces `01-scaffolder.md`,
`02-runner.md`, and `BENCHMARK.md`. Settled decisions and conventions
live in [CONTEXT.md](CONTEXT.md); this file cites them by number.

---

## 1. What culm is

One binary, two halves (decision 1).

- **The scaffolder** stands up a polyglot workspace: prettier, eslint,
  rustfmt, clippy, tsconfig paths, ignore files, hooks, CI, and a
  workspace manifest, all composed from layers. Runs once per project.
  A bad scaffold is noticed in ten seconds.
- **The runner** runs a workspace's tasks in dependency order and caches
  them by content. Runs hundreds of times a day. A wrong cache hit ships
  broken code and is trusted while doing it.

The scaffolder ships first and is the acquisition channel; the runner is
what retains (decision 2). The scaffolder never emits configuration only
culm's runner can consume (decision 3).

**The gap.** `create-nx-workspace` will not produce a Cargo workspace,
and `cargo-generate` will not produce the JavaScript half. culm treats
the polyglot case as the main case.

---

## 2. The scaffolder

### 2.1 Layers

A layer is `layers/<category>/<id>/`: a `layer.toml` plus the files only
that layer owns. **No combination of layers is ever authored by hand**
(decision 4). Identity is always the qualified `<category>/<id>`
(decision 18).

| Category | Cardinality | Members |
| --- | --- | --- |
| base | exactly one | `base` |
| shape | exactly one | `single-app`, `monorepo`, `tooling-only` |
| frontend | 0-1 single-app, any monorepo, none tooling-only | `nuxt`, `next`, `react-vite`, `vue-vite`, `astro`, `svelte` |
| backend | as frontend | `axum`, `actix`, `express`, `fastify`, `nestjs`, `go-chi` |
| data | as frontend | `sqlx`, `prisma`, `drizzle` |
| toolchain | implied; one or more under tooling-only | `node-pnpm`, `rust-cargo`, `go-mod` |
| quality | zero or more, defaults on | `prettier`, `eslint`, `rustfmt`, `clippy`, `husky`, `commitlint`, `editorconfig` |
| runner | exactly one, default `none` | `nx`, `turborepo`, `moon`, `culm`, `none` |
| infra | zero or more | `docker-compose`, `dockerfile`, `github-actions` |
| editor | zero or more | `vscode`, `zed` |

Cardinality lives on the category in `src/layer/category.rs`, never in
pairwise `conflicts`. The user never picks a language: `axum` implies
Rust, which implies `rust-cargo`, `rustfmt`, and the matching hook.

### 2.2 The manifest

```toml
id       = "husky"
category = "quality"
requires = ["toolchain/node-pnpm"]
default  = true

[[files]]           # owned by this layer alone, {{var}} interpolated
from = "files/.husky/pre-commit"
to   = ".husky/pre-commit"
mode = 0o755

[[merge]]           # a file other layers also touch
target   = "package.json"
strategy = "json-deep"
[merge.value]
scripts = { prepare = "husky" }

[[install]]         # run after writing; no versions, ever (decision 5)
manager  = "pnpm"
dev      = true
packages = ["husky", "lint-staged"]
```

- A file another layer might touch is merged into, never copied.
- `order` is explicit wherever sequence is observable (hook bodies, CI
  steps).
- An app layer never hardcodes its own depth: it uses the layout
  variables in `src/scaffold/layout.rs` (`{{app_dir}}`, `{{to_root}}`,
  `{{cd_app_dir}}`, and the rest).

### 2.3 The merge engine

The actual product. Everything else copies files.

| Strategy | Used for |
| --- | --- |
| `json-deep` | `package.json`, tsconfig: objects merge, arrays union and sort, differing scalars are an error |
| `toml-members` | `Cargo.toml` `[workspace].members` |
| `yaml-list` | `pnpm-workspace.yaml` globs |
| `line-block` | `.gitignore`, `.env.example`: one block per layer, sorted by id |
| `hook-script` | `.husky/*`: shebang, then bodies by `order` |
| `yaml-steps` | CI workflows: steps by `order` within a job |

Rules:

- **Order independence.** Any permutation of a layer set renders
  byte-identical output. Proven by proptest.
- **Collisions are errors naming both layers**, never last-write-wins.
- **All or nothing.** The whole file set is built and validated in
  memory before anything touches disk.
- **Sorted output everywhere**, which is what makes the above testable.

### 2.4 The wizard

`culm new <name>` with no `--layer` or `--preset`, on a real terminal
only. Order: shape, frontend, backend, data, toolchain (tooling-only
only), quality, infra, editor, runner. Data offers only the layers whose
toolchain an app already chosen brings, and is skipped when none fits. Two rules: every question has a flag,
and the resolved plan is printed and confirmed before anything is
written (`--yes` skips it).

`culm tui [name]`, which bare `culm` opens on a terminal, is the same
wizard between a start screen (name, demo or create) and a review screen in
place of the `[y/N]` prompt. It is a demo unless `--yes` or the start
screen says create, and a demo ends by printing the equivalent `culm new`
command. Both open with an intro (`src/wizard/splash.rs`) that waits for a
key and is skipped under `NO_COLOR`, `CULM_NO_BANNER`, or on a terminal too
small for it.

- **Quitting is confirmed and saves.** Answers go to
  `<data dir>/culm/drafts/`, keyed by the project's full path, and are
  dropped once the workspace is written. Esc in the box cancels it.
- **An unticked default stays out**, passed on as an opt-out.
- **A folder with files in it** is refused by `culm new`. `culm tui` offers
  another name, adding only what is missing, or replacing what culm
  generates. It never deletes, never writes through a symbolic link, checks
  every path before the first write, and stops if the folder changed during
  the review.

### 2.5 Presets

A preset is a name, a description, and a list of qualified layer ids, in
TOML (decision 20). Sources, in lookup order: first-party (`monorepo`,
`frontend`, `backend`, compiled in), a local `./file.toml`, a git URL
(`github:user/repo[/path.toml][@ref]`). `--save-preset NAME` writes the
fully resolved run back out. `--layer` given with `--preset` extends
the preset; a layer it already names is not repeated, and a clash (a
second shape) is a selection error. No hosted registry before v2
(decision 6).

### 2.6 Version resolution

Decision 5 as behaviour:

1. Layer files contain no version numbers.
2. After writing, `pnpm add`, `cargo add`, and `go get` write versions
   and lockfiles.
3. Where a config shape is bound to a major, the package spec carries a
   range inline, for example `typescript@<6`. Every such cap is listed in
   `tests/layers.rs` with its reason; any other version fails the test.
4. "Newest" excludes releases younger than N days (`--min-release-age`,
   default 3, `0` turns it off):
   - **pnpm** enforces it itself: `toolchain/node-pnpm` writes
     `minimumReleaseAge` (minutes) into `pnpm-workspace.yaml` for every JS
     workspace, which covers every dependency, transitive ones included.
   - **Cargo and Go** have no such setting, so culm asks crates.io and the
     Go proxy and names the version (`src/install/release_age.rs`). Cargo
     also gets a `cargo update --precise`, since the lockfile would
     otherwise resolve the newest compatible release anyway. Direct
     dependencies only.
   - A registry that cannot be reached fails the install loudly; it never
     silently skips the guard.

### 2.7 Template CI

`templates.yml` runs weekly (frameworks change shape once or twice a
year) and by hand as the gate for any new or re-harvested layer:

- every layer that emits an application, installed, built, linted, and
  tested against the live registries;
- each first-party preset on Linux and macOS;
- a two-app monorepo built through each runner backend's own tool (`nx`,
  `turbo`, `moon`, `culm`), decision 19's bar for the backends;
- every layer whose build culm caches, built, restored from the cache, and
  verified.

A red run means re-harvest that layer by hand. Nothing automated rewrites
a template.

### 2.8 Kill criteria

- **A generated workspace fails to build and CI did not catch it before
  a user did.** The layer matrix is too wide. Cut layers until CI is
  trustworthy again.
- **The merge engine needs a special case for a specific pair of
  layers.** Either the strategy set is wrong, or that layer should not
  exist.
- **Nobody uses it.** If telemetry after three months public shows
  scaffolds only from our own machines, the runner has no audience
  either. Stop.
- **Writing a layer takes longer than writing the config by hand.**

### 2.9 Adding a layer later (planned, not built)

`culm add <layer>...` adds layers to a workspace culm already made. The
scaffolder runs once per project; this is its reason to run again.

```
culm add infra/dockerfile            plan, confirm, write, install
culm add quality/husky --dry-run     the plan and the exact changes only
culm add backend/axum --have ...     for a workspace with no record yet
```

`--yes`, `--no-install`, `--min-release-age`, and `--layers-dir` mean what
they mean for `culm new`.

**The rule everything follows from: never lose the user's work.** Where
culm cannot tell how to combine its change with an edit, it stops before
writing anything and prints what to add by hand.

**The record.** `culm new` writes `.culm/workspace.toml`, committed with
the project: the culm version, the project name, the resolved layers, the
defaults left out, and each application's directory. Nothing needs it to
build or run, so deleting it only costs `culm add`, and decision 3 holds.
Without it, `--have <ID>` names the layers already there, and the record is
written once the add succeeds.

**Finding the change.** The current binary assembles two workspaces in
memory, the recorded selection and the same one plus the new layers. The
difference is what the new layers contribute. Both come from one version,
so a template that changed between releases never shows up as a change.

| On disk | What `add` does |
| --- | --- |
| Not there | Creates it |
| Exactly the recorded selection's render | Replaces it with the new render |
| Edited, and only adding is needed | Adds the new part, by the rules below |
| Edited, and the new part clashes | Stops, naming the file and both values |
| A file only the new layer owns, already there | Stops, unless it is identical |

| Strategy | Adding to an edited file |
| --- | --- |
| `json-deep` | Sets missing keys and array members; a different existing value is a clash. `package.json` always takes this path, since `pnpm add` edits it |
| `toml-members` | Adds to `members`, keeping comments and order |
| `yaml-list` | Adds missing entries and settings |
| `line-block` | Appends the layer's `# layer:` block |
| `hook-script` | Inserts the layer's block by its `order` |
| `yaml-steps`, runner config | Not attempted: stops and prints the part to add |

**What can be added.**

- **First:** `quality`, `infra`, `editor`, and `data` layers. A layer
  brings what it `requires`. A default the user left out stays out.
- **Then applications**, with every existing one kept in its recorded
  directory. Before decision 25 the layout depends only on how many
  applications there are (`src/scaffold/layout.rs`): one lives in `src/`,
  two or more in `src/<id>/`. Recomputing it would move the first
  application, so its directory has to be fixed by the record.
  - Rust applications live in `crates/<id>/`, so they can join any
    workspace.
  - A JavaScript or Go application can join only where the existing ones
    are already under `src/<id>/`. Beside an application that owns `src/`
    it is refused with the reason, since it would land inside that one's
    sources.
- **Never:** `shape` and `base`. Changing the `runner`, and removing or
  upgrading a layer, are separate features and not part of this one.

**Safety.** The checks `culm tui` makes in an existing folder apply
unchanged: every path before the first write, and nothing through a
symbolic link. `add` also refuses a repository with uncommitted changes,
or a folder with no repository, unless `--allow-dirty` is given, so git can
always undo it. Only the new layers' install commands run.

**Proof.**

- For every pair of layers that keeps the layout, `new A` then `add B`
  writes the same bytes as `new A B`. A property test, like the merge
  engine's order independence.
- Every strategy has a test that a user's edit survives, and one that a
  clash leaves the whole workspace untouched.
- Adding a layer that is already there changes nothing and says so.
- `templates.yml` adds a layer to a real workspace, then builds and tests
  it.

**Steps**, each useful by itself:

| | Scope |
| --- | --- |
| a1 | The record, written by `culm new` and `culm tui`, and the monorepo layout of decision 25 |
| a2 | `culm add --dry-run`: both assemblies, the difference, every clash |
| a3 | Writing and installing, for `quality`, `infra`, `editor`, and `data` |
| a4 | Applications, with recorded directories |
| a5 | `culm add` with no layer opens the picker, showing only what fits |

**Settled 2026-12-28:** the record is `.culm/workspace.toml` (decision 24),
and `shape/monorepo` always uses `src/<id>/`, even for one application
(decision 25). The layout changes for new workspaces only; an older one
gets its record through `--have`.

**Also check:** telemetry gains a command name, and the receiver has to
accept it before a release sends it (docs/TELEMETRY.md).

**Kill criterion.** `add` needs a rule for one specific layer or pair of
layers, the same line the merge engine holds.

---

## 3. The runner

### 3.1 The problem

A polyglot repository has two dependency graphs and two lockfiles, and
every existing runner treats one as real and the other as a plugin. The
failure that matters most is **a wrong cache hit**: it ships a broken
build that every other developer and CI run then trusts.

Nx, Turborepo, Bazel, Moon, and Pants all exist; Moon is the closest and
should be read in full before any new runner design. **This may be the
half without a real gap.** If there is a wedge, it is narrow: cache-key
correctness across `Cargo.lock`, `pnpm-lock.yaml`, sources, and
environment inputs at once. Not "a better Nx".

### 3.2 Interface

```
culm run <task> [--parallel]     a task and its dependency closure
culm run --affected <REF>        tasks touched since REF, plus downstream
culm run <task> --no-cache       run for real, read and write nothing
culm run <task> --verify         run for real, fail if output differs from the cache
culm cache stats|clear           the local store
culm graph --format list|dot     the task graph
```

```toml
# culm.toml, one per project (decision 22)
[tasks.build]
command = "cargo build --release"
inputs = ["src/**/*.rs", "Cargo.toml", "Cargo.lock"]
outputs = ["target/release/backend"]
cache = true

[tasks.test]
command = "cargo nextest run"
inputs = ["src/**/*.rs", "tests/**/*.rs", "Cargo.toml"]
depends_on = ["build"]
cache = true
declared_env = ["RUSTFLAGS"]
```

`persistent = true` marks a task that never exits on its own, such as a
dev server: `--affected` never selects it, and naming it still runs it.
`culm new` writes it on every generated `dev`.

culm does not know what `cargo` or `vite` is: a command, input globs,
output paths. Parsing only ever gains fields, so a `culm.toml` written
today is never a migration later.

**Workspaces.** A root `culm.toml` with a `[workspace]` table makes every
other `culm.toml` under it (honouring `.gitignore`) a project, named by
its path from the root. Tasks become `<project>:<task>` and run in their
own project directory.

```toml
# apps/web/culm.toml
[project]
dependencies = ["libs/ui"]

[tasks.build]
command = "pnpm run build"
inputs = ["src/**/*", "package.json", "../../pnpm-lock.yaml"]
depends_on = ["^build"]   # build in libs/ui; also "codegen" or "libs/ui:build"
```

At the root, `culm run build` runs `build` in every project that has one;
inside a project, only that project's. Without `[workspace]`, one
`culm.toml` is the whole run and names stay bare.

### 3.3 The cache key

For each task: hash inputs by content (never mtime), check local then
remote cache, restore on a hit, run and record on a miss.

**The key includes everything, or it is a bug waiting to happen:** the
task's name, the command, every input file's content hash, the values of
`declared_env` only (never the whole environment, and unset is not
empty), each dependency's own key, the platform, and culm's own version.
Too broad costs a miss, which is merely disappointing. Too narrow serves
stale output, which is dangerous. `CacheKey::digest` only ever gains
inputs, each one a reviewed decision.

Rules that follow from it (`src/runner/cache.rs`):

- A task with no `inputs` is never cached, and neither is one whose
  dependency has no key: nothing vouches for what they read.
- A key is computed just before its task runs, since inputs are often a
  dependency's outputs.
- Input globs honour `.gitignore`; a literal path is always read. Output
  paths must stay inside the project, since they are deleted before a
  restore, which is what keeps a stale file from surviving a hit.
- `declared_env` takes a prefix, `VITE_*`, for a framework that reads every
  variable with one. A bare `*` is not a prefix.
- A task whose outputs hold a symbolic link is run but not recorded, since
  the store keeps file contents only.
- `culm new` caches a `build` only when the layer's `[build]` table says
  what it writes and reads. `next`, `nuxt`, and `svelte` have none: they
  stamp a random or time based id into every build. Cargo's shared
  `target/` lies outside the project, so Rust builds are not cached.
- Only a successful run is recorded. A restore verifies every object
  before touching the workspace, and restores executable bits.

### 3.4 `cas`

A content-addressable store (decision 11): bytes stored under their own
blake3 hash, so identical content is stored once and a corrupted object
is detected on read. A `CacheEntry` maps each output path, stdout, and
stderr to a digest, plus the exit code and duration, and is looked up by
the key's digest. Lives at the OS cache dir under `culm/cas`.

### 3.5 Milestones

| | Scope |
| --- | --- |
| r0.1 | Sequential run respecting `depends_on`, no cache |
| r0.2 | Content hashing, local cache, hit/miss reporting. **The checkpoint:** two weeks of real use, every hit checked by hand against a fresh build, before anything else is written |
| r0.3 | `--affected` via git diff, parallel execution by dependency level |
| r0.4 | Remote cache over plain HTTP, so CI and every developer share hits |
| r1.0 | Platform binaries, `graph --format dot`, the section 4 benchmark |

### 3.6 Correctness testing

A `cache_correctness` suite runs fixture workspaces twice and asserts the
second run's output bytes equal the first's. It never trusts culm's own
"cache hit" line. Single-threaded, since it drives real subprocesses and
filesystem state.

### 3.7 Kill criteria

Preserved unchanged from the original runner document. Do not soften
these.

- **r0.2's honest two-week check finds even one incorrect cache hit** a
  human would not have caught without deliberately looking for it. A
  build cache that is wrong sometimes is worse than no cache, and this is
  where that principle gets tested against reality rather than left as a
  nice sentence.
- **Moon or Pants closes the gap** named in section 2 with real adoption
  before this reaches r0.3. They have more resources and more runway on
  exactly this thesis; the honest move is switching rather than
  competing.
- **Nx's non-JS support improves enough** that the daily pain motivating
  this stops being felt on the Klassivox workspace. If the incumbent
  stops hurting, the dogfooding premise evaporates, because there is no
  more pain to be an expert in.
- **The r1.0 benchmark shows no meaningful win over Nx** on the real
  Klassivox workspace, not a synthetic one. "Roughly the same speed, but
  self-built" is not a reason for anyone else to adopt it.
- **Any point before r0.2 where writing `culm.toml` feels like more work
  than the Nx configuration already in place.** If the replacement is not
  obviously less annoying than the incumbent on day one, on the one
  workspace with perfect information, it will not be less annoying
  anywhere else.

The default expectation going in should be that this half **might stop at
r0.2**, and that stopping there, having learned graph algorithms and
content hashing and confirmed the market is too crowded to win, is
success rather than failure.

("Section 2" above is section 3.1 in this file.)

---

## 4. Benchmark method

Against Nx on a copy of the real Klassivox workspace, never a synthetic
one, and never by modifying Klassivox itself (decision 13). Needs
multi-project `culm run` first (section 5).

**Workloads**, each for both tools:

1. **Cold:** no cache, fresh clone, build every project.
2. **Warm, no changes:** every task should hit. Output bytes are diffed
   against the cold run before the timing counts.
3. **Warm, one file changed** in `packages/klassivox-ui`, a dependency of
   several apps: downstream reruns, unrelated tasks do not.

**Method:** five runs per workload, drop the first, report the median of
the other four.

**Reported:** wall clock, cache hit rate, byte-for-byte output match per
task (any mismatch disqualifies, whatever the speed), and peak memory of
the orchestrating process.

**Not claimed:** anything general about culm versus Nx, or about Nx's
ceiling. No number is published without the full method, including the
byte check.

**Status:** not measured.

---

## 5. Status

### Where it stands, checked 2026-12-28

- **Scaffolder:** the v0.1 scope is built. A React workspace installs,
  builds, and tests. A Rust (axum) one hung on install on a network with
  broken IPv6, and worked with `--min-release-age 0`; fixed the same
  day.
- **Runner:** coded through r0.3, held at the r0.2 checkpoint. No record
  of the two weeks having started. Ordering, hits, restores, rebuilds
  after a change, and `--verify` were correct on a two-project workspace.
- **Tests:** all 431 pass locally.
- **CI:** never green, in 25 `ci` runs and 18 `templates` runs.
- **Release:** 0.1.1 is on crates.io, 0.1.2 is not released.

Next, in order:

1. Get `ci.yml` and `templates.yml` green with the work listed first under
   "Left: code".
2. Release 0.1.2, after the schema 3 rollout.
3. The r0.2 checkpoint, with `culm add` (section 2.9) built meanwhile.
4. If it passes: remote cache wiring, then the benchmark.
5. npm, Homebrew, and the telemetry dashboard.
6. Later: the editor layers, JVM, C/C++, and the Klassivox preset.

culm is only these two halves; the cache, TUI, presets, and telemetry
serve them. The one possible third piece is the paid hosted remote cache
(decision 14), which is not built. If the runner fails its checkpoint,
culm is a scaffolder (decision 1).

### Built

**Scaffolder**

- The layer format, catalog, selection validation, and all six merge
  strategies (`yaml-list` also carries integer and boolean settings), with
  the order independence proptest.
- 39 layers across all ten categories, every application layer verified
  by a real install and build in both shapes.
- `culm new`: flags, wizard (with a data screen filtered by toolchain),
  presets (first-party, file, git URL) extendable with `--layer`,
  `--save-preset`, installs for pnpm, cargo, and go, and the release age
  guard (section 2.6).
- `culm tui`, `culm new --dry-run`, and `culm list layers|presets`
  (section 2.4). The first two share one planner, `src/cli/workspace.rs`.
- Runner backend config for Nx, Turborepo, Moon, and culm, written by
  `culm new`.
- Telemetry, schema 3, Rust side and receiver code (decision 9 amended
  2026-09-26 and 2026-11-04; docs/TELEMETRY.md): error codes, toolchain
  versions, cache time saved, `--verify` mismatches, and more. The
  receiver accepts schema 2 and 3; `migrations/0003_schema_3.sql` upgrades
  the live table.
- The private telemetry dashboard (`telemetry/dashboard/`): a read-only
  Worker behind Cloudflare Access that verifies Access's token itself.
  Built and tested locally, not deployed.

**Runner**

- r0.1, r0.2 in code, r0.3: ordered runs, the content-addressed cache
  with `--no-cache` and `--verify` (its summary reports verified tasks,
  not cache hits), `--affected`, `--parallel`, and `persistent` tasks
  that `--affected` never starts.
- Multi-project workspaces (section 3.2).
- `culm graph`, `culm cache`, and a remote cache client (not wired in).
- `tests/cache_correctness.rs`, which checks restored bytes rather than
  trusting a "cache hit" line.

**Around both**

- CI: `ci.yml` (fmt, clippy, tests, `cargo deny`,
  `cargo publish --dry-run`, macOS and Windows), `advisories.yml` (daily
  `cargo deny` and `cargo audit`), `templates.yml`
  (section 2.7), `release.yml` (five binaries, `SHA256SUMS`,
  `installer.sh`, crates.io publishing on a version tag, and by-hand
  publishing to npm and the Homebrew tap).
- Distribution code for all four channels of handbook 0004: `installer.sh`,
  `npm/` (launcher and platform packages), `packaging/homebrew/`, and the
  crate metadata.

### Left: code

**Written and proven locally 2026-12-28, waiting on a green run of both
workflows.** Locally means every entry of the `templates.yml` matrix on
Linux, against the live registries:

- **Install hang.** Every lookup has timeouts and is tried again over IPv4
  when no connection could be made (`src/net.rs`), and `culm new` says when
  it is checking release ages. ureq's own move to the next address was not
  enough: it halves the time for each one, so behind several dead IPv6
  addresses the first IPv4 one gets too little.
- **Advisories.** The affected crates are updated, `git2` to 0.22 among
  them. `advisories.yml` now checks daily, and `ci.yml` no longer does.
- **`templates.yml`.** pnpm's version comes from `package.json`, and the
  matrix uses the script names the layers really have.
- **Cached builds** (section 3.3) for `react-vite`, `vue-vite`, `astro`,
  and `nestjs`, each proven by the `restore` job of `templates.yml`.
- **No `build` task** for `express` and `fastify`, which have no build
  script. The one they got failed, and `test` depended on it.
- **`frontend/svelte`** follows SvelteKit 3, which dropped
  `svelte.config.js`, `$lib`, and `$env`. No new project built before.
- **Blocked install scripts** no longer fail `culm new`:
  `strictDepBuilds = false` in `toolchain/node-pnpm`. The scripts stay
  blocked and pnpm warns. NestJS could not install under pnpm 12.
- **A single app under `runner/culm`** runs its scripts with `pnpm -C ..`.
  pnpm stops looking for `package.json` at the first `node_modules`, and
  an Astro build leaves one in `src/`, so every later run failed.
- **Long project names** no longer fail `format:check` in the frontends.
- **`runner/moon`** runs each app with its own toolchain, in its own
  folder. It gave every app `pnpm run`, Rust and Go ones included.
- **GitHub Actions** moved to releases that run on Node 24.

**Scaffolder**

- `culm add <layer>` for an existing workspace (section 2.9). Planned
  2026-12-28 as the next feature, after 0.1.2. Its open questions are
  settled (decisions 24 and 25).
- `editor/vim` and `editor/nvim` layers carrying the owner's own setup, so
  choosing either in the wizard brings it along. Requested 2026-12-22; not
  scheduled. To settle first: whether the setup lands in the workspace, as
  every layer does today, or in the user's home configuration, which culm
  has never written to. Suggested 2026-12-28: the workspace. The owner has
  not decided.
- JVM, then C/C++ layers (decision 7). Large; not scheduled.
  `src/install/maven_central.rs` is the start of the JVM install path.

**Runner, held for the r0.2 checkpoint (section 3.5)**

Decision 2 says the checkpoint does not move, so these wait until two
weeks of real use find no wrong hit:

- Remote cache wiring: local, then remote, then run; upload after
  recording; an `/entries/<key>` endpoint on the client. Optionally a
  self-hostable `culm cache serve`.
- The benchmark harness (section 4): copy Klassivox to a temporary
  directory, add `culm.toml` files kept in this repository, run the
  method.

### Left: owner

Needs accounts, secrets, or time rather than code.

- **The r0.2 checkpoint:** two weeks of real use with `--verify` runs,
  every hit checked. Decides whether the held runner work happens at all.
  Use a workspace whose `build` is cached, or the restores that matter
  most go untested.
- **Telemetry:** the receiver is deployed (2026-11-04) at
  `culm-telemetry.shownzy001.workers.dev`, and `DEFAULT_ENDPOINT` points
  at it from 0.1.1. Before publishing the release that sends schema 3:
  apply migration 0003 remotely and redeploy the receiver (docs/DEPLOY.md,
  "Rolling out schema 3"). Optional later: serve it at
  `telemetry.culm.dev` once that domain is on the account.
- **Dashboard:** deploy `telemetry/dashboard/`, set up Cloudflare Access
  (email code and GitHub, owner only), and fill in its three settings
  (docs/DEPLOY.md, "Deploying the dashboard").
- **Registries:** the `culm` crate is published (0.1.1). Still open:
  claim `culm` and `@zunetra` on npm, add `NPM_TOKEN`; create
  `zunetra/homebrew-tap` and `HOMEBREW_TAP_TOKEN`. crates.io needs no
  token: `release.yml` publishes through trusted publishing.
- **Release:** v0.1.1 is tagged and published. The next release (0.1.2)
  sends schema 3; roll it out in the order above.
- **Benchmark:** run and publish it, once the harness exists.
- **Docs site:** `TELEMETRY.md` currently points at GitHub.
- **Klassivox as a published preset** (decision 17), paused by choice.
