# Resume parser

A [Laravel for Rust](https://laravel.com/rust/docs) API that reads uploaded CVs/resumes (PDF) with an AI agent (Gemini or OpenRouter) and answers the candidate's details in normal apply's keys.

## Endpoint

`POST /api/candidate/resumes/parse` with 1–5 PDFs (10 MB each) as `files[]`. Answers `{"data": {...}}`, or a 502 with `code: "resume_parser_unavailable"` when no provider could read them.

Answers are kept in `resume_parse_results` under the files' SHA-256 for `AI_RESUME_CACHE_TTL` minutes (0 turns this off), so the same files are not read twice. Each call is logged in `ai_usage_logs` and `ai_parse_logs`, without the resume's content.

## Setup

```bash
cp .env.example .env   # set GEMINI_API_KEY / OPENROUTER_API_KEY and AI_RESUME_*
laravel migrate
laravel dev
```

Run the tests with `cargo test`.
