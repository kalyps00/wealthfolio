# AGENTS.md

Shared instructions for agents working on Wealthfolio, a local-first finance app
with a React frontend, Tauri desktop/mobile runtime, and Axum web server.

## Working agreements

- Resolve routine implementation choices from nearby code. State material
  assumptions; ask when ambiguity changes scope, public behavior, data
  compatibility, or an irreversible action.
- Prefer the smallest readable change that satisfies the task. Avoid speculative
  features and abstractions; preserve validation at external input and
  persistence boundaries.
- Reuse before adding infrastructure: trace the existing service, event, queue,
  and error handling before proposing a new mechanism. Extend those first.
- Before adding a migration, persisted state, worker, retry mechanism, or
  synchronization primitive, explain the concrete failure it prevents and why
  existing mechanisms cannot handle it. Separate required behavior from optional
  resilience; do not add optional resilience without agreement.
- Match existing style. Do not refactor unrelated code or reformat adjacent
  files. Remove only imports, variables, and functions made unused by your
  changes.
- Preserve existing user changes. Report unrelated issues rather than fixing
  them.
- For multi-step work, give a brief plan with verification steps. Keep plans
  clear and concise; identify what is reused, added, and deferred, and list
  unresolved questions only when they need an answer.

## Architecture boundaries for fixes and refactors

Before implementation, trace the affected execution path and identify whether
proposed changes alter network calls or provider settings, synchronous versus
background execution, persistence or events, ownership of business logic,
failure propagation, retries, or user-edit precedence.

For small fixes and behavior-preserving refactors, preserve these boundaries. If
a boundary change is necessary, explain the previous and proposed behavior, why
the existing mechanism is insufficient, and the required validation before
proceeding. Include an explicit **Architecture impact** note in the plan and PR
description: either name the boundaries that remain unchanged, or describe the
changes and their validation. Revisit this note if the implementation expands.
Do not call a change a refactor if it changes observable behavior, side effects,
or execution timing.

Test architectural invariants as well as successful outcomes: disabled providers
receive no requests, local resolution does not acquire new network dependencies,
provider failures stay isolated, and enrichment preserves user edits. In final
reports and PR descriptions, state changed boundaries and distinguish tested
guarantees from unverified assumptions.

## Architecture and implementation

- Frontend code lives in `apps/frontend/src/`; shared TypeScript packages live
  in `packages/`. Reuse `@wealthfolio/ui` components and existing feature
  patterns.
- Frontend calls go through `@/adapters`. `apps/frontend/vite.config.ts` selects
  Tauri or web adapters at build time using `BUILD_TARGET`; `adapters/index.ts`
  defaults to Tauri for TypeScript checking, as does the `#platform` alias in
  `apps/frontend/tsconfig.json`. TypeScript includes the frontend source tree,
  but these aliases do not validate both runtime configurations equivalently.
- Shared domain calls live in `apps/frontend/src/adapters/shared/` and use
  `shared/platform.ts`, which resolves through `#platform`. Runtime-specific
  operations live in `adapters/tauri/` and `adapters/web/`; some features own
  local adapters. Follow the relevant existing domain instead of creating a new
  layer.
- Keep Tauri commands (`apps/tauri/src/commands/`) and Axum handlers
  (`apps/server/src/api/`) thin. Put shared business logic in the owning Rust
  crate; core services live in `crates/core/`, persistence and migrations in
  `crates/storage-sqlite/`. Add schema changes as new migrations in
  `crates/storage-sqlite/migrations/`; never edit a migration already shipped.
- Portfolio reads in `crates/core` that load a whole history or run the engine
  (performance, valuation history) run off the async workers inside their
  service, through `blocking` in `crates/core/src/portfolio/coordinator/mod.rs`,
  so callers await them directly rather than wrapping them in `spawn_blocking`.
  Give new history-sized reads the same treatment.
- Classifications of core records, such as which asset kinds are alternative,
  belong to `crates/core`. The portfolio engine receives them as facts that
  `crates/core/src/portfolio/coordinator/facts.rs` derives, as it does
  `Asset::contract_multiplier`; the engine must not keep its own copy of such a
  rule. Core models may call the engine only to ask about the engine's own
  capabilities, such as which cost basis methods it computes.

When adding or changing a backend call, trace both runtime paths: the frontend
adapter/export, Tauri command registration in `apps/tauri/src/lib.rs`, web
command mapping in `apps/frontend/src/adapters/web/core.ts`, and Axum
route/handler. Use `apps/frontend/src/adapters/shared/accounts.ts` as a
shared-call example and
`apps/frontend/src/adapters/adapter-command-parity.test.ts` to check wiring.

For UI work, use React Router in `apps/frontend/src/routes.tsx`, existing
react-hook-form/Zod form patterns, and theme tokens in
`apps/frontend/src/globals.css`. Prefer interfaces for object shapes, named
component exports, and lowercase-with-dashes directories; avoid TypeScript
enums. For Rust domain errors, follow the existing `Result`/`Option` and
`thiserror` patterns. Clippy rejects `unwrap()` and `panic!` outside tests:
return an error with `?`, or use `expect("why it cannot fail")` for a proven
invariant.

UI must work right-to-left: logical classes and inline styles (`ms-`, `start-`,
`text-end`, `insetInlineStart`), physical only where the side is literal;
`rtl:rotate-180` on forward/back icons; `inline-start`/`inline-end` popup sides;
`useDirection()` for key or scroll handling; values via the formatting hooks.
Details in `apps/frontend/src/i18n/README.md`.

## Persisted identifiers and security

- Reuse named constants for secret-store keys and identifiers shared across code
  paths. Put shared constants in the owning module/crate; preserve persisted key
  values when replacing literals.
- Preserve local-first SQLite storage and existing opt-in broker/device-sync
  boundaries. Do not introduce new storage or transmission of financial data
  outside the requested scope.
- Access secrets through `SecretStore` in `crates/core/src/secrets/mod.rs`.
  Tauri uses native credential storage (`apps/tauri/src/secret_store.rs`); the
  web server uses a file-backed store with configured encryption
  (`apps/server/src/secrets/mod.rs`, `apps/server/src/config.rs`). Preserve
  these protections; do not add plaintext persistence or browser localStorage
  for secrets.
- Never log secrets or financial data.

## Setup and commands

Run commands from the repository root unless noted. Use the Node version in
`.node-version`, pnpm version in `package.json`, and Rust toolchain in
`rust-toolchain.toml`. Install JS dependencies with
`pnpm install --frozen-lockfile`. Build package declarations with
`pnpm build:types` before standalone frontend checks/builds in a fresh checkout;
`pnpm type-check` includes that step.

| Task                       | Command / scope                                                                |
| -------------------------- | ------------------------------------------------------------------------------ |
| Desktop development        | `pnpm tauri dev` (persistent dev process)                                      |
| Web development            | `pnpm dev:web` (persistent dev process)                                        |
| TS tests, one run          | `pnpm --filter frontend exec vitest run` (append a test path for focused runs) |
| TS formatting, lint, types | `pnpm check` (does not run tests, builds, or Rust checks)                      |
| TS type checks             | `pnpm type-check`                                                              |
| Web frontend build         | `pnpm build`                                                                   |
| Tauri frontend build       | `pnpm build:tauri` (does not compile Rust)                                     |
| Focused Rust tests         | `cargo test --locked -p <crate> <test_filter>`                                 |
| Rust runtime compilation   | `cargo check --locked -p wealthfolio-app -p wealthfolio-server`                |

## Validation by change

Start with focused regression checks, then cover the affected consumers. After
checks pass, repeat or broaden them only for new changes, failures, or
unresolved risk. Do not substitute a running dev server for a completed build
check.

- **Documentation/instructions:** verify referenced paths, commands, imports,
  and consistency; check formatting and diff. Application builds/tests are
  unnecessary.
- **Frontend or shared TS packages:** run relevant one-shot tests, lint, and
  `pnpm type-check`. Routine component changes do not require both builds. For
  adapter/runtime wiring, Vite/build configuration, dependencies, or shared
  package changes affecting both bundles, run `pnpm build` and
  `pnpm build:tauri`. For target-specific build changes, build that target.
- **Adapter/API wiring:** also run
  `pnpm --filter frontend exec vitest run src/adapters/adapter-command-parity.test.ts`;
  check affected Rust runtimes and relevant handler/service tests.
- **Rust logic or persistence:** run focused crate tests,
  `cargo fmt --all -- --check`, and Clippy for affected crates with
  `cargo clippy --locked -p <crate> --all-targets --all-features -- -D warnings`.
  Compile affected consumers; shared backend changes require both runtime
  packages in the command above. CI runs Clippy across `--workspace`.
- **UI text/translations:** update affected keys and plural forms in every
  supported locale; run `pnpm --filter frontend i18n:check`.
- **UI behavior/layout:** exercise the changed flow, also with `?dir=rtl`. Run
  `pnpm test:e2e:net-worth` for relevant net-worth layout changes and
  `pnpm test:e2e:addon-sandbox` for addon sandbox changes. For application
  flows, use `pnpm test:e2e` or focused specs. Before running E2E tests, consult
  `.claude/skills/run-e2e-tests/SKILL.md` and `e2e/README.md` for setup; use the
  selected suite's script/config for its server and browser requirements.

For full PR checks and environment prerequisites, consult
`.github/workflows/pr-check.yml` and relevant specialized workflows when working
in that area. Rust storage outbox tests need
`CONNECT_API_URL=http://test.local`; Tauri compilation needs frontend assets at
the configured `frontendDist` (build with `pnpm build:tauri`; CI documents its
placeholder setup). Native/mobile checks also require the target's system
dependencies and SDKs.

Report checks that were blocked or not run and why; never imply they passed.
Review the final diff for unrelated changes before finishing.

## Code review rules

Challenge whether each new mechanism needs to exist, not only whether it works.

For bug-fix reviews:

- Trace the reported symptom through the actual execution path before judging
  the fix. Establish why the original code fails and how the change prevents it.
- Seek a reproduction or regression test that fails before and passes after.
- Distinguish confirmed findings, hypotheses, and unverified behavior.
- “No regressions found” does not mean “the reported bug is fixed.” If
  root-cause evidence is missing, explicitly conclude **“fix not verified”**; do
  not imply approval.
- Inspect the exact PR revision and report validation limitations.

---

<!-- [CUSTOM] BEGIN: Private Fork Rules -->

# Private Fork Rules (Personal Polish Portfolio Tracker)

> **Precedence:** The rules in this section govern all custom work in this
> private fork and take precedence over upstream instructions above whenever
> they differ (for example, database table isolation and Docker/web-first
> priorities). Keep upstream sections above untouched to minimize merge
> conflicts.

## 1. Project Context & Target Environment

- **Purpose:** Personal, single-user fork of Wealthfolio tailored for Polish
  retail investing and tax reporting.
- **Development vs. Production:**
  - Developed and tested locally on an `x86_64` Linux laptop.
  - Deployed as a self-hosted Docker container (`linux/arm64`) on a Raspberry
    Pi 5.
  - The Axum web server (`wealthfolio-server`) + web frontend bundle
    (`BUILD_TARGET=web`) is the primary target; `apps/tauri` is secondary (keep
    the Rust workspace compiling cleanly, but do not spend effort on native
    desktop/mobile-only UI polish unless needed).
- **Planned Custom Features:**
  1. **Custom UI Theme:** Custom color palette overrides via CSS variables /
     Tailwind v4 (`apps/frontend/src/custom/theme/` or custom theme definition).
  2. **Polish Retail Treasury Bonds (EDO, COI, TOS):** Interest accrual,
     capitalization, GUS CPI inflation indexation, and early redemption fee
     calculations.
  3. **PIT-38 Tax Tracker:** FIFO cost-basis calculation in PLN, NBP D-1
     exchange rates, taxable vs. IKE/IKZE account separation, and foreign
     dividend withholding tax (WHT) reporting.
  4. **Transaction Importers:** Parsers for XTB exports (XLSX/CSV) and Polish
     bank statements.
- **Repository Map:**
  - `apps/frontend/` — React + TypeScript + Vite + Tailwind CSS v4 + shadcn
    frontend. Entry: `src/main.tsx`, shell/routes: `src/routes.tsx` &
    `src/app-screen-routes.tsx`, styling/themes: `src/globals.css` &
    `src/themes/definitions/`, API adapters: `src/adapters/` (`shared/`, `web/`,
    `tauri/`).
  - `apps/server/` — Axum web server (`wealthfolio-server` Docker binary). API
    router & handlers in `src/api.rs` and `src/api/`, state in
    `src/main_lib.rs`, config in `src/config.rs`.
  - `apps/tauri/` — Desktop/mobile Tauri runtime (stubbed out during Docker
    builds).
  - `crates/` — Shared Rust workspace crates: `core` (domain services),
    `storage-sqlite` (Diesel ORM + `rusqlite` + SQLCipher, embedded migrations
    in `crates/storage-sqlite/migrations/`), `portfolio-engine` (valuation &
    performance engine), `market-data`, `http`, `spending`, `ai`, `agent-tools`,
    `wealthfolio-mcp`, `connect`, `device-sync`.
  - `packages/` — Shared TypeScript packages (`ui`, `addon-sdk`,
    `addon-dev-tools`).
  - `Dockerfile`, `compose.yml`, `compose.dev.yml`, `compose.proxy.yml` —
    Multi-stage Docker build (`node:24-alpine` frontend, `rust:1.99.1-alpine` +
    `tonistiigi/xx` + `cargo-chef` cross-compiled backend, `alpine:3.24`
    non-root runtime exposing port `8088`, `/data` volume, default
    `WF_DB_PATH=/data/wealthfolio.db`).
- **Database Safety Rule:** Local development, experiments, and automated tests
  must **ALWAYS** run against an isolated local test SQLite database (for
  example via `.env.web` / `WF_DB_PATH` pointing to a local dev/test `.db`
  file). **NEVER** point local dev or tests at the production database or
  production backups.

## 2. Git & Upstream Sync Workflow

- **`main` is sacred:** Branch `main` is ALWAYS a clean, unmodified mirror of
  `upstream/main` (`https://github.com/wealthfolio/wealthfolio.git`). Never
  commit custom changes directly to `main`.
- **Where custom work lives:** All fork customizations live exclusively on the
  `custom` branch (and short-lived feature branches branched from and merged
  back into `custom`).
- **Upstream Sync Procedure:** Always prefer `merge` over `rebase` when syncing
  `main` into `custom`, so conflicts are resolved once and branch history is
  never rewritten:

  ```bash
  git fetch upstream
  git checkout main
  git merge upstream/main --ff-only
  git checkout custom
  git merge main
  ```

- **Conflict Memory (`rerere`):** Enable Git `rerere` locally so repeated merge
  conflict resolutions are recorded and reused automatically:

  ```bash
  git config rerere.enabled true
  ```

## 3. Code Isolation & Conflict Minimization Rules (CRITICAL)

- **Dedicated Custom Directories & Modules:** All custom business logic, UI
  views, theme overrides, parsers, and API clients must live in isolated custom
  locations:
  - **Frontend:** `apps/frontend/src/custom/` (e.g., `theme/`, `bonds/`,
    `pit38/`, `importers/`, `adapters/`).
  - **Backend (Rust):** Prefer a dedicated workspace crate (e.g.,
    `crates/custom/`) or isolated `custom/` submodules under the owning crate
    (`apps/server/src/api/custom/`, `crates/core/src/custom/`,
    `crates/storage-sqlite/src/custom/`). Keep Axum handlers thin and place
    domain logic in Rust library modules with thorough unit tests.
- **Minimal Upstream Touches:** Modify upstream files only at the bare minimum
  wiring points (for example, a single line adding a route in
  `apps/frontend/src/app-screen-routes.tsx`, a navigation menu item, a custom
  CSS import in `apps/frontend/src/main.tsx` or `globals.css`, or mounting a
  custom Axum sub-router in `apps/server/src/api.rs`). Never refactor or
  reformat surrounding upstream code.
- **Explicit `[CUSTOM]` Markers:** Annotate EVERY edit inside an upstream file
  with a concise marker comment so custom lines stand out immediately during
  future merges:
  - TypeScript / Rust: `// [CUSTOM] <short reason>`
  - CSS: `/* [CUSTOM] <short reason> */`
  - TOML / YAML / Dockerfile: `# [CUSTOM] <short reason>`
  - Markdown / HTML: `<!-- [CUSTOM] <short reason> -->`
- **Database Schema Isolation:**
  - Store fork-specific data in dedicated tables prefixed with `custom_` (e.g.,
    `custom_bonds`, `custom_bond_rates`, `custom_nbp_rates`,
    `custom_tax_accounts`, `custom_import_batches`).
  - Do **not** alter existing upstream tables unless strictly unavoidable.
  - Keep custom schema initialization/migrations isolated from upstream Diesel
    migrations and `crates/storage-sqlite/src/schema.rs` whenever possible
    (e.g., dedicated `custom_` schema bootstrap/migrations run after upstream
    migrations, or clearly separated `*_custom_*` migrations) to avoid merge
    conflicts on `schema.rs` and migration ordering.

## 4. Domain Rules (Poland)

Use exact decimal arithmetic (`rust_decimal::Decimal`) for all monetary, FX,
interest, and tax calculations — never floating-point (`f64`).

- **NBP Exchange Rates (D-1 Rule):**
  - Convert foreign-currency amounts (buys, sells, commissions/fees, dividends,
    foreign withholding tax) to PLN using the NBP Table A average rate
    (`kurs średni NBP`) from the **last business day preceding the transaction
    date (D-1)** (Art. 11a ustawy o PIT).
  - If D-1 falls on a weekend, Polish public holiday, or any date without a
    published Table A table, walk backward day-by-day until the most recent
    published NBP Table A rate is found.
  - Cache fetched NBP rates in `custom_nbp_rates` so historical calculations
    remain fast, offline-reproducible, and deterministic.
- **PIT-38 & FIFO in PLN:**
  - Match disposals of stocks/ETFs using **FIFO** (First-In, First-Out) per
    asset/account, with all proceeds, acquisition costs, and commissions
    converted to PLN at their respective D-1 NBP rates.
  - Tax rate on capital gains: 19% (Belka tax). Track taxable revenue
    (`przychód`), deductible costs (`koszty uzyskania przychodu`), and net
    income/loss (`dochód/strata`) per tax year.
- **Taxable vs. IKE / IKZE Accounts:**
  - Explicitly classify accounts as standard taxable vs. tax-advantaged
    retirement wrappers (**IKE**, **IKZE**, and OIPE if applicable).
  - Transactions and dividends inside IKE/IKZE accounts are **excluded** from
    PIT-38 taxable calculations, while still included in overall portfolio
    holdings and net worth.
- **Foreign Dividends & Withholding Tax (WHT):**
  - Convert gross dividend and foreign tax withheld to PLN at the D-1 NBP rate
    preceding the payout date.
  - Calculate Polish tax due (19% of gross PLN dividend), credit foreign WHT up
    to the applicable double-taxation treaty cap (e.g., 15% for US equities with
    W-8BEN), and report the remaining Polish top-up tax due in PIT-38.
- **Polish Retail Treasury Bonds (`Obligacje Skarbowe`: EDO, COI, TOS):**
  - Nominal face value: `100.00 PLN` per bond.
  - **TOS** (3-year fixed): fixed annual rate with annual interest
    capitalization (`kapitalizacja roczna`); 19% Belka tax settled at maturity
    or early redemption.
  - **COI** (4-year inflation-indexed): fixed rate in Year 1; Years 2–4 =
    `max(0%, GUS annual CPI y/y) + fixed margin`; annual interest payout (no
    capitalization, 19% Belka tax deducted on each payout).
  - **EDO** (10-year inflation-indexed): fixed rate in Year 1; Years 2–10 =
    `max(0%, GUS annual CPI y/y) + fixed margin`; annual interest
    capitalization; 19% Belka tax deferred until maturity or early redemption.
  - **Early Redemption Fee (`opłata za wcześniejszy wykup`):** Configurable per
    bond series/type (varies by issue series, e.g., 2.00–3.00 PLN for EDO,
    0.70–2.00 PLN for COI, 1.00 PLN for TOS), capped at accrued interest so
    principal never drops below nominal `100.00 PLN`. Valuation should expose
    both gross accrued value and net early-redemption value (after early
    redemption fee and 19% Belka tax on remaining interest).

## 5. Build & Deployment Notes (`linux/arm64` / Raspberry Pi 5)

- **Cross-Compilation & Alpine/musl Compatibility:**
  - The production Docker image (`Dockerfile`) cross-compiles
    `wealthfolio-server` for `linux/arm64` (`aarch64-unknown-linux-musl`) on
    Alpine Linux using `tonistiigi/xx`, `cargo-chef`, and statically linked
    vendored OpenSSL/SQLCipher.
  - **Do not** add Rust or Node dependencies that fail to cross-compile to
    `aarch64-unknown-linux-musl` or require glibc-only prebuilt binaries /
    non-vendored C libraries. Prefer pure-Rust crates (e.g., `calamine`, `csv`,
    `rust_decimal`, `reqwest` with `rustls`).
  - Always keep `Cargo.lock` and `pnpm-lock.yaml` in sync after dependency
    changes — `Dockerfile` builds with `cargo --locked` and
    `pnpm install --frozen-lockfile`.
- **Raspberry Pi 5 Runtime Constraints:**
  - `compose.yml` runs the container as non-root (`1000:1000`), with a
    `read_only: true` root filesystem, writable `/data` volume, `64M` `/tmp`
    tmpfs, and a default `512M` memory limit. Keep all persistent state under
    `/data` (via `WF_DATA_DIR` / `WF_DB_PATH`) and avoid high-memory in-process
    workloads.
  - Whenever adding new crates or changing build/Docker files, verify the ARM64
    container build with Docker Buildx:
    `docker buildx build --platform linux/arm64 .`

<!-- [CUSTOM] END: Private Fork Rules -->
