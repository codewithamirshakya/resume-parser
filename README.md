# Resume parser

A [Laravel for Rust](https://laravel.com/rust/docs) API that reads uploaded CVs/resumes (PDF) with an AI agent (Gemini or OpenRouter) and answers the candidate's details in normal apply's keys.

## Endpoint

`POST /api/candidate/resumes/parse` with 1–5 PDFs (10 MB each) as `files[]`. Answers `{"data": {...}}`, or a 502 with `code: "resume_parser_unavailable"` when no provider could read them.

Answers are kept in `resume_parse_results` under the files' SHA-256 for `AI_RESUME_CACHE_TTL` minutes (0 turns this off), so the same files are not read twice. Each call is logged in `ai_usage_logs` and `ai_parse_logs`, without the resume's content.

## API documentation

`crates/laravel-api-docs` documents the API as OpenAPI 3.1 without annotations, by reading the route table and each handler's source: its validated input and `#[validate(..)]` rules, the `Json` and `json!` bodies it returns, its error type's status, the responses of its middleware, and the doc comments. In the `local` environment it is at `/docs/api` (the document at `/docs/api.json`); set `API_DOCS_ENABLED` to serve it elsewhere. The page is [Scalar](https://scalar.com), with search (⌘K) and a request client that uploads files; `API_DOCS_UI=stoplight` uses Stoplight Elements instead. Set `API_DOCS_TITLE` to name the API. `laravel api-docs:export` writes the document to `api.json`.

## Setup

```bash
cp .env.example .env   # set GEMINI_API_KEY / OPENROUTER_API_KEY and AI_RESUME_*
laravel migrate
laravel dev
```

Run the tests with `cargo test`.
