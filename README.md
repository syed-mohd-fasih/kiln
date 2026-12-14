# Kiln

A local-first CLI that composes new projects from each ecosystem's own
scaffolding tools: `create-next-app`, `composer create-project`, `dotnet new`.
It lays out the result in a predictable structure, writes a README, database
configuration and `.gitignore`, and initializes a Git repository.
Generated projects have no dependency on Kiln.

## Install

```sh
cargo install --path .
```

## Usage

```sh
kiln new <name> [--frontend nextjs|none] [--backend laravel|dotnet|none] [--database postgres|mysql|sqlserver|none]
```

```sh
kiln new shop --frontend nextjs --backend laravel --database postgres
kiln new api --backend dotnet --database sqlserver
kiln new site --frontend nextjs        # prompts for backend and database
kiln new site --frontend nextjs --yes  # no prompts; the rest is left out
kiln new shop --frontend nextjs --dry-run
kiln new shop --recipe stack.toml
```

| Option | |
|---|---|
| `--recipe <file>` | Read the stack and provider options from a recipe (see below). Flags override it. |
| `--yes`, `-y` | Never prompt. Components not given are left out. Implied when stdin is not a terminal. |
| `--dry-run` | Check the required tools and print every step, then exit. |
| `--verbose`, `-v` | Stream each tool's output instead of showing progress. Apps are then created one at a time. |
| `--path <dir>` | Create the project inside `<dir>` instead of the current directory. |
| `--keep-on-failure` | Don't delete the partly created project if a step fails. |

The frontend and backend are created in parallel. Each tool's output goes to a
log file; if a step fails, Kiln shows the end of the log and where to find the
rest.

### Recipes

A recipe is a TOML file describing a stack, so the same setup can be reused for
many projects. The project name is not part of it.

```toml
frontend = "nextjs"     # nextjs | none
backend = "dotnet"      # laravel | dotnet | none
database = "postgres"   # postgres | mysql | sqlserver | none

[nextjs]
package-manager = "pnpm"

[dotnet]
controllers = true
```

A component the recipe leaves out is not created, and recipes never prompt.
Unknown keys and values are errors.

Provider options (all optional):

| Table | Option | Default | |
|---|---|---|---|
| `[nextjs]` | `version` | `"16"` | create-next-app version or npm tag |
| | `package-manager` | `"npm"` | `npm`, `pnpm`, `yarn` or `bun` |
| | `typescript` | `true` | `false` for JavaScript |
| | `tailwind` | `true` | |
| | `src-dir` | `true` | |
| `[laravel]` | `version` | `"^13.0"` | Composer constraint for `laravel/laravel` |
| `[dotnet]` | `framework` | `"net10.0"` | Target framework |
| | `controllers` | `false` | Controllers instead of minimal APIs |
| | `openapi` | `true` | |

Versions are pinned to releases Kiln is tested against, because Kiln edits some
generated files and needs to know their shape. Override them at your own risk.

### What gets generated

```text
shop/
├── frontend/      Next.js (create-next-app)
├── backend/       Laravel (composer) or ASP.NET Core Web API (dotnet new)
├── docs/README.md
├── compose.yaml   when a database is selected
├── .env.example   when a database is selected
├── .gitignore
└── README.md
```

When several components are selected, Kiln connects them:

- **Frontend + backend:** the backend serves its API on `http://localhost:8000`
  and accepts requests from the frontend (Laravel: `php artisan install:api`;
  ASP.NET Core: a fixed port and a CORS policy). The frontend gets
  `NEXT_PUBLIC_API_URL` in a committed `frontend/.env.development`.
- **Backend + database:** Laravel's `.env` and `.env.example` get the `DB_*`
  values. ASP.NET Core gets a `Default` connection string in
  `appsettings.Development.json`.

What was configured is listed in the generated project's README.

Databases are configuration only: Kiln never pulls images or starts containers.
`cp .env.example .env && docker compose up -d` starts the database. Ports are
bound to `127.0.0.1`.

### Required tools

| Component | Needs on PATH |
|---|---|
| Next.js | `node` ≥ 20.9, `npx`, plus `pnpm`/`yarn`/`bun` if chosen |
| Laravel | `php` ≥ 8.3 (for Laravel 13), `composer` ≥ 2.2 |
| ASP.NET Core | `dotnet` SDK ≥ the target framework (10.0 by default) |
| always | `git` |

Kiln checks these, including versions, before creating anything; `--dry-run`
shows the result. Docker is not required.

### Safety

- The destination must not exist. Kiln never writes into an existing directory
  or overwrites a file.
- If a step fails or you press Ctrl-C, Kiln deletes the directory it created
  in this run, and nothing else.
- Exactly one Git repository is created, at the project root, after everything
  else has succeeded. No commits or remotes are made.

## Development

```sh
cargo test
```

CI runs formatting, clippy and the tests on Linux, macOS and Windows. A weekly
workflow (`e2e.yml`, also runnable by hand) creates real projects with the real
tools and builds them, so upstream template changes are caught early.

The tests don't need Node, PHP or .NET installed. Only `git` is used, by one
end-to-end test.

### Architecture

```text
src/
├── cli.rs          argument definitions (clap)
├── config.rs       project name validation, prompting, config resolution
├── recipe.rs       recipe files
├── plan.rs         Plan / Step: the data that describes a run
├── scaffold.rs     builds the Plan; generates README, docs, .gitignore
├── edit.rs         targeted edits to generated files (.env keys, JSON values, anchored inserts)
├── exec.rs         preflight checks, executes a Plan (parallel lanes), rollback
├── ui.rs           progress display
├── version.rs      parsing tool versions
├── update.rs       `kiln update`
└── providers/      one module per technology
```

Providers don't perform any I/O. They return `Step`s (run a command, or write
a file) and `exec` carries them out. To add a framework, add an enum variant
in `providers/mod.rs` and a module that implements `AppProvider` (or
`DatabaseProvider`). Connecting components goes through `AppProvider`'s
optional hooks (`serve_api`, `use_api`, `connect_database`). Each provider
edits only its own files, and `scaffold::wiring` decides which pairs to connect.
