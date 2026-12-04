# laravel-api-docs

OpenAPI 3.1 documentation for [Laravel for Rust](https://laravel.com/rust/docs) applications, with no annotations. It reads your route table and your handlers' source, and serves an interactive page with search and a request client that can upload files.

From each route's handler it documents:

- **The request**: the body your handler validates (`Valid<T>`, `Json<T>`, `Form<T>`) with each field's `#[validate(..)]` rules (`required`, `max_length`, `email`, `one_of`, `min_items`, `mimes`, `max_kilobytes` and more). A struct with `UploadedFile` fields becomes a `multipart/form-data` upload. `Query<T>` and `Path<T>` become typed parameters.
- **The response**: `Json<T>` of your own structs and enums (with serde's `rename`, `rename_all`, `skip` and `flatten`), and the shape of the `json!({..})` bodies a handler builds, including the types of the variables in them.
- **The errors**: a `422` for validated input, your error type's status (`#[status(404)]`, or the `StatusCode` its `IntoResponse` returns) with its `#[error("..")]` message, and the responses of the route's middleware (`Throttle` → 429, `LimitUploads` → 413, `Timeout` → 503, ...).
- **The descriptions**: each handler's `///` comment, its first sentence as the summary; and the doc comments of your types and fields.

## Installation

Add the crate. From crates.io, once it is published:

```shell
cargo add laravel-api-docs
```

Or from Git:

```toml
[dependencies]
laravel-api-docs = { git = "https://github.com/codewithamirshakya/api-documentation" }
```

Register its service provider in `src/app.rs`:

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(laravel_api_docs::ApiDocsServiceProvider);
    })
```

And give it your routes when the application starts, in `src/main.rs`:

```rust
fn main() -> ExitCode {
    let app = app::create();
    laravel_api_docs::remember_routes(&app);

    app.run()
}
```

Open `/docs/api` while `APP_ENV=local`. The document itself is at `/docs/api.json`.

## Configuration

Every setting is an environment variable:

| Variable | Default | Means |
| --- | --- | --- |
| `API_DOCS_ENABLED` | unset | Serve the documentation. Unset, it is served in the `local` environment only. |
| `API_DOCS_PATH` | `docs/api` | Where the page is served; the document is this path with `.json`. |
| `API_DOCS_API_PATH` | `api` | The prefix of the routes to document. Empty documents every route. |
| `API_DOCS_TITLE` | `APP_NAME` | The API's name. |
| `API_DOCS_VERSION` | `0.1.0` | The API's version. |
| `API_DOCS_DESCRIPTION` | unset | An introduction for the overview. |
| `API_DOCS_UI` | `scalar` | The page: `scalar`, or `stoplight` for Stoplight Elements. |
| `API_DOCS_SOURCE` | `src` | Your application's source directory. |
| `API_DOCS_CRATE` | `app` | Your application's library name, which its handler paths start with. |

## Exporting the document

```shell
laravel api-docs:export --path api.json
```

writes the document to a file, to commit, publish or generate clients from.

## Writing documentable handlers

The documentation is only as good as what the source says, so:

- Give each handler a `///` comment. Its first sentence is the operation's summary.
- Validate input with a `#[laravel::input]` struct and put the rules on its fields.
- Return `Json<YourType>` where you can. For `Json<Value>`, build the body with `json!` in the handler, from variables whose types the handler shows (`let post = Post::find(..)`, `let parsed = parse(..).await?`).
- Give error types a status (`#[derive(Status)]` with `#[status(..)]`) and an `#[error("..")]` message.

## How it works

The route table gives each route's methods, URI, handler path (such as `app::http::handlers::posts::store`) and middleware. The package parses every file under `src/` with `syn`, follows the handler path and your `use` statements (re-exports included) to the handler and the types it names, and builds the schemas from them. The document is built on each request to `/docs/api.json`, so it is always current. It reads source, so it is meant for development; export the document for anything else.

## License

MIT
