# sux

An HTTP router for Rust with borrowed path captures, async handlers, and precomputed middleware. The Rust segment trie implements the routing and middleware semantics of the original project. [sux for Go](https://code.icod.de/dalu/sux)

## Quick start

Register a route with `HttpHandler::new` and return a boxed async block. `HttpHandler::sync` accepts a closure that returns a response directly. The request owns its body, and the captures stay available across await points.

```rust
use http_body_util::BodyExt;
use sux::{Body, HttpHandler, Method, Request, Response, Router};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut router = Router::new();
    router.route(
        Method::Get,
        "/users/:id",
        HttpHandler::new(|request, params| {
            Box::pin(async move {
                tokio::task::yield_now().await;
                let id = params.get("id").unwrap();
                let query = request.uri().query().unwrap_or("");
                Response::new(format!("user {id}, {query}").into())
            })
        }),
    )?;

    let request = Request::builder()
        .uri("/users/42?details=true")
        .body(Body::empty())?;
    let response = router.serve(request).await;
    assert_eq!(
        response.into_body().collect().await?.to_bytes(),
        "user 42, details=true"
    );
    Ok(())
}
```

`Request` and `Response` are aliases for the `http` types with `sux::Body` as the default. Initialize a buffered body from `Bytes`, `String`, or a static string. `Body::new` wraps a streaming body and forwards data frames, trailers, and errors. The router can run on any executor that supports the handler futures.

### Hyper

Enable the `hyper` feature and pass `Router::into_hyper()` to a Hyper 1 connection builder. The returned service is cloneable and shares the route table across connections. The included example uses Hyper HTTP/1 and Tokio.

```sh
cargo run --features hyper --example hyper
curl http://127.0.0.1:8080/api/users/42
curl -I http://127.0.0.1:8080/api/users/42
```

## Route patterns

- Static segments take precedence over `:name` parameters, then terminal `*name` wildcards. The matcher tries the next choice when a more specific branch reaches a dead end.
- A parameter captures one nonempty segment. A wildcard captures the remaining nonempty suffix and preserves repeated and trailing slashes within its capture.
- Matching ignores empty segments. For example, `/users//42/` matches `/users/:id`. Case and dot segments are matched literally.
- HTTP routing uses the raw URI path. Percent escapes stay encoded, including `%2F`, and the handler can read the query from the original request URI. Go's `net/http` supplies a decoded path to its router.
- Patterns must start with `/`. Empty or repeated capture names, nonterminal wildcards, spaces, ASCII control characters, query delimiters, and fragment delimiters return a `RouteError`. A method can have only one route of a given shape, so `/users/:id` and `/users/:name` conflict.

`Router::recognize` returns the captures from a path lookup. `contains` also works for HTTP and text routes. The original `insert`, `handler`, and `dispatch` APIs remain available for synchronous text handlers. HTTP requests to text routes receive a plain-text response. Direct `dispatch` calls the text handler without the HTTP middleware chain.

## Middleware and groups

Global middleware wraps every registered route, including routes registered before the middleware was added. The first global wrapper runs outermost, followed by parent-group and subgroup wrappers in registration order. A group applies middleware to subsequent registrations. Sibling groups inherit independently.

```rust
use sux::{HttpHandler, Method, Router};

fn main() -> Result<(), sux::RouteError> {
    let mut router = Router::new();
    let mut api = router.group("/api")?;
    api.use_middleware(|next| {
        HttpHandler::new(move |request, params| {
            let response = next.call(request, params);
            Box::pin(async move {
                let mut response = response.await;
                response.headers_mut().insert("x-api-version", "1".parse().unwrap());
                response
            })
        })
    });

    let mut users = api.group("/users")?;
    users.insert(Method::Get, "/:id", |params| {
        format!("user {}", params.get("id").unwrap())
    })?;
    Ok(())
}
```

Middleware can read the captures, modify the request, or return a response without calling the next handler. The captures refer to the route selected from the original URI. Chains are built during registration and global middleware updates.

## HTTP status handling

- An unmatched path returns **404**. A path registered under another method returns **405** with an `Allow` header. Disable that lookup with `enable_method_not_allowed_check(false)`. Use `set_not_found` and `set_method_not_allowed` to customize the responses. Fallback handlers receive empty captures and run outside the route middleware chain.
- **HEAD** matches an explicit HEAD route by default. `enable_automatic_head(true)` enables GET fallback when an explicit HEAD route fails to match. The handler sees the original HEAD method. All HEAD responses carry headers and an empty body.
- **OPTIONS** matches an explicit OPTIONS route by default. `enable_automatic_options(true)` enables **204** responses with `Allow` for known paths and `OPTIONS *`. The latter lists methods across the router. Explicit OPTIONS handlers take priority.

## Tests and benchmarks

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo bench --bench router
cargo test --release --lib measure_thresholds -- --ignored --nocapture
```

The benchmark compares path lookup with matchit and in-process HTTP dispatch with Axum. It checks matching and response statuses before timing, constructs equivalent requests from pre-parsed URIs, and reads named captures in each parameter handler. Timings include response construction and exclude network I/O. Axum's raw path extractor also percent-decodes captures. The 1,000-route case rotates through 257 distinct paths.

Representative timings in nanoseconds per operation on an Intel Core i9-14900K with Rust 1.100.1, matchit 0.9.2, and Axum 0.8.9. Each value is the median of seven 25 ms samples on one logical CPU. sux includes HTTP method selection in path lookup. The Axum pass-through middleware uses `from_fn`.

| Case | sux lookup | matchit lookup | sux HTTP | Axum HTTP |
|---|---:|---:|---:|---:|
| Static root | 24 | 16 | 183 | 344 |
| Deep static | 48 | 11 | 231 | 353 |
| One parameter | 38 | 26 | 222 | 536 |
| Three parameters | 94 | 71 | 255 | 796 |
| Wildcard | 42 | 30 | 224 | 386 |
| Static-to-parameter backtracking | 61 | 55 | 239 | 552 |
| 1,000 static routes | 60 | 26 | 253 | 400 |
| Two middleware layers | | | 199 | 763 |
| 404 | 24 | 9 | 237 | 332 |
| 405 | | | 266 | 456 |

### Storage thresholds

Static children stay in a vector through 12 siblings and promote to a hash map on the 13th distinct child. With 75% hits, shared-prefix names at fan-out 16 took 28.7 ns with the vector and 15.6 ns with the map. Varied names at the same fan-out took 11.8 ns with the vector and 16.3 ns with the map. The threshold balances the two workloads.

The first eight capture values stay inline. Deeper matches spill to a vector. Eight slots measured 32–42 ns for the mixed capture workload across the two runs with the final node layout. Twelve slots occupied 224 bytes and measured 41–43 ns, compared with 160 bytes for eight slots.
