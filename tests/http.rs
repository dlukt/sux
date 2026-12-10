use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use http_body_util::BodyExt;
use sux::http::{Method as HttpMethod, header};
use sux::{Body, Bytes, HttpHandler, Method, Request, Response, RouteError, Router, StatusCode};

fn request(method: HttpMethod, path: &str) -> Request {
    Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap()
}

async fn body(response: Response) -> Bytes {
    response.into_body().collect().await.unwrap().to_bytes()
}

#[tokio::test]
async fn request_and_response_with_borrowed_async_captures() {
    let mut router = Router::new();
    router
        .route(
            Method::Post,
            "/users/:id/files/*rest",
            HttpHandler::new(|req, params| {
                Box::pin(async move {
                    assert_eq!(req.uri().query(), Some("download=1"));
                    assert_eq!(req.headers()["x-request"], "example");
                    assert_eq!(req.extensions().get::<u32>(), Some(&42));

                    let id = params.get("id").unwrap();
                    let rest = params.get("rest").unwrap();
                    let path = req.uri().path();
                    assert_eq!(id.as_ptr(), path["/users/".len()..].as_ptr());
                    assert_eq!(rest.as_ptr(), path["/users/a%20b/files/".len()..].as_ptr());
                    let bytes = req.into_body().collect().await.unwrap().to_bytes();
                    tokio::task::yield_now().await;
                    assert_eq!(params.len(), 2);
                    assert!(params.iter().eq([("id", "a%20b"), ("rest", "x%2Fy//z/")]));
                    assert_eq!(params.get("absent"), None);
                    assert_eq!(bytes, "request bytes");
                    Response::builder()
                        .status(StatusCode::CREATED)
                        .header("x-user", id)
                        .body(format!("{id}:{rest}").into())
                        .unwrap()
                })
            }),
        )
        .unwrap();

    let mut request = Request::builder()
        .method(HttpMethod::POST)
        .uri("/users/a%20b/files/x%2Fy//z/?download=1")
        .header("x-request", "example")
        .body("request bytes".into())
        .unwrap();
    request.extensions_mut().insert(42_u32);
    let response = router.serve(request).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()["x-user"], "a%20b");
    assert_eq!(body(response).await, "a%20b:x%2Fy//z/");
}

#[tokio::test]
async fn default_statuses_and_allow_header() {
    let mut router = Router::new();
    router
        .insert(Method::Get, "/users/:id", |_| "get".to_owned())
        .unwrap();
    router
        .insert(Method::Delete, "/users/:name", |_| "delete".to_owned())
        .unwrap();
    router
        .insert(Method::Put, "/elsewhere", |_| String::new())
        .unwrap();

    for method in [
        HttpMethod::POST,
        HttpMethod::OPTIONS,
        "PROPFIND".parse().unwrap(),
    ] {
        let response = router.serve(request(method, "/users/42")).await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers()[header::ALLOW], "GET, DELETE");
        assert_eq!(body(response).await, "Method Not Allowed");
    }

    let response = router.serve(request(HttpMethod::HEAD, "/users/42")).await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "18");
    assert!(body(response).await.is_empty());

    let response = router.serve(request(HttpMethod::GET, "/missing")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(!response.headers().contains_key(header::ALLOW));
    assert_eq!(body(response).await, "404 page not found\n");

    router.enable_method_not_allowed_check(false);
    let response = router.serve(request(HttpMethod::POST, "/users/42")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(!response.headers().contains_key(header::ALLOW));
}

#[tokio::test]
async fn custom_fallbacks_receive_the_request_and_empty_captures() {
    let mut router = Router::new();
    router
        .insert(Method::Get, "/users/:id", |_| String::new())
        .unwrap();
    router.use_middleware(|_| HttpHandler::sync(|_, _| panic!("fallbacks bypass middleware")));
    router.set_not_found(HttpHandler::sync(|req, params| {
        assert!(params.is_empty());
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(req.uri().path().to_owned().into())
            .unwrap()
    }));
    router.set_method_not_allowed(HttpHandler::new(|req, params| {
        Box::pin(async move {
            assert!(params.is_empty());
            tokio::task::yield_now().await;
            Response::builder()
                .status(StatusCode::METHOD_NOT_ALLOWED)
                .header("x-request-method", req.method().as_str())
                .body("custom 405".into())
                .unwrap()
        })
    }));

    let response = router.serve(request(HttpMethod::GET, "/missing")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(body(response).await, "/missing");

    let response = router.serve(request(HttpMethod::POST, "/users/9")).await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[header::ALLOW], "GET");
    assert_eq!(response.headers()["x-request-method"], "POST");
    assert_eq!(body(response).await, "custom 405");
}

#[tokio::test]
async fn explicit_head_and_options_win_and_automatic_handling_is_opt_in() {
    let mut router = Router::new();
    router.enable_automatic_head(true);
    router.enable_automatic_options(true);
    router
        .route(
            Method::Get,
            "/items/:id",
            HttpHandler::sync(|req, params| {
                assert_eq!(req.method(), HttpMethod::HEAD);
                Response::builder()
                    .header("x-handler", "get")
                    .body(format!("Item {}", params.get("id").unwrap()).into())
                    .unwrap()
            }),
        )
        .unwrap();
    router
        .route(
            Method::Head,
            "/items/explicit",
            HttpHandler::sync(|_, _| {
                Response::builder()
                    .status(StatusCode::ACCEPTED)
                    .header(header::CONTENT_LENGTH, "100")
                    .body("not sent".into())
                    .unwrap()
            }),
        )
        .unwrap();
    router
        .insert(Method::Head, "/items/:other/extra", |_| {
            "nested HEAD".into()
        })
        .unwrap();
    router
        .insert(Method::Options, "/items/explicit", |_| {
            "explicit options".to_owned()
        })
        .unwrap();
    router
        .insert(Method::Post, "/other", |_| String::new())
        .unwrap();
    router.use_middleware(|next| {
        HttpHandler::new(move |req, params| {
            let result = next.call(req, params);
            Box::pin(async move {
                let mut response = result.await;
                response
                    .headers_mut()
                    .insert("x-layer", "applied".parse().unwrap());
                response
            })
        })
    });

    let response = router.serve(request(HttpMethod::HEAD, "/items/123")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-handler"], "get");
    assert_eq!(response.headers()["x-layer"], "applied");
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "8");
    assert!(body(response).await.is_empty());

    let response = router
        .serve(request(HttpMethod::HEAD, "/items/explicit"))
        .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "100");
    assert!(body(response).await.is_empty());

    let response = router
        .serve(request(HttpMethod::OPTIONS, "/items/explicit"))
        .await;
    assert_eq!(body(response).await, "explicit options");

    router.enable_method_not_allowed_check(false);
    let response = router
        .serve(request(HttpMethod::OPTIONS, "/items/123"))
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(response.headers()[header::ALLOW], "GET, HEAD, OPTIONS");
    assert!(!response.headers().contains_key("x-layer"));
    assert!(body(response).await.is_empty());

    let response = router.serve(request(HttpMethod::OPTIONS, "*")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        response.headers()[header::ALLOW],
        "GET, HEAD, POST, OPTIONS"
    );

    for (method, target) in [(HttpMethod::OPTIONS, "/missing"), (HttpMethod::GET, "*")] {
        assert_eq!(
            router.serve(request(method, target)).await.status(),
            StatusCode::NOT_FOUND
        );
    }

    router.enable_method_not_allowed_check(true);
    let response = router.serve(request(HttpMethod::PUT, "/items/123")).await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[header::ALLOW], "GET, HEAD, OPTIONS");
}

#[tokio::test]
async fn empty_and_bodyless_head_responses() {
    let mut router = Router::new();
    router.enable_automatic_options(true);
    router
        .route(
            Method::Head,
            "/",
            HttpHandler::sync(|_, _| {
                Response::builder()
                    .status(StatusCode::NO_CONTENT)
                    .body(Body::empty())
                    .unwrap()
            }),
        )
        .unwrap();

    let response = router.serve(request(HttpMethod::HEAD, "/")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(!response.headers().contains_key(header::CONTENT_LENGTH));
    assert!(body(response).await.is_empty());

    let response = router.serve(request(HttpMethod::HEAD, "/missing")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "19");
    assert!(body(response).await.is_empty());

    let mut empty = Router::new();
    empty.enable_automatic_options(true);
    let response = empty.serve(request(HttpMethod::OPTIONS, "*")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(response.headers()[header::ALLOW], "OPTIONS");

    assert_eq!(
        Router::new()
            .serve(request(HttpMethod::OPTIONS, "*"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        router
            .serve(request(HttpMethod::CONNECT, "example.test:443"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[derive(Default)]
struct Log {
    built: AtomicUsize,
    events: Mutex<Vec<(&'static str, bool)>>,
}

fn layer(name: &'static str, log: &Arc<Log>) -> impl Fn(HttpHandler) -> HttpHandler + use<> {
    let log = log.clone();
    move |next| {
        log.built.fetch_add(1, Ordering::Relaxed);
        let log = log.clone();
        HttpHandler::new(move |req, params| {
            log.events.lock().unwrap().push((name, true));
            let result = next.call(req, params);
            let log = log.clone();
            Box::pin(async move {
                let response = result.await;
                log.events.lock().unwrap().push((name, false));
                response
            })
        })
    }
}

#[tokio::test]
async fn group_and_global_chains_are_precomputed_and_ordered() {
    let mut router = Router::new();
    let log = Arc::new(Log::default());
    router.use_middleware(layer("first", &log));
    {
        let mut group = router.group("api/:version/").unwrap();
        group.use_middleware(layer("api", &log));
        group
            .insert(Method::Get, "/", |_| "early".to_owned())
            .unwrap();
        {
            let mut sibling = group.group("/sibling").unwrap();
            sibling.use_middleware(layer("sibling", &log));
            sibling
                .insert(Method::Get, "/", |_| "sibling".to_owned())
                .unwrap();
        }
        group.use_middleware(layer("late", &log));
        let mut nested = group.group("/users").unwrap();
        nested.use_middleware(layer("users", &log));
        nested
            .route(
                Method::Get,
                "/:id",
                HttpHandler::sync(|_, params| {
                    Response::new(
                        format!(
                            "{}:{}",
                            params.get("version").unwrap(),
                            params.get("id").unwrap()
                        )
                        .into(),
                    )
                }),
            )
            .unwrap();
    }
    assert_eq!(log.built.load(Ordering::Relaxed), 9);
    router.use_middleware(layer("second", &log));
    assert_eq!(log.built.load(Ordering::Relaxed), 21);

    for (path, text, layers) in [
        ("/api/v1/", "early", &["first", "second", "api"][..]),
        (
            "/api/v1/sibling",
            "sibling",
            &["first", "second", "api", "sibling"],
        ),
        (
            "/api/v1/users/7",
            "v1:7",
            &["first", "second", "api", "late", "users"],
        ),
        (
            "/api/v1/users/9",
            "v1:9",
            &["first", "second", "api", "late", "users"],
        ),
    ] {
        let response = router.serve(request(HttpMethod::GET, path)).await;
        assert_eq!(body(response).await, text);
        let expected: Vec<_> = layers
            .iter()
            .map(|&name| (name, true))
            .chain(layers.iter().rev().map(|&name| (name, false)))
            .collect();
        assert_eq!(std::mem::take(&mut *log.events.lock().unwrap()), expected);
    }
    assert_eq!(log.built.load(Ordering::Relaxed), 21);
    assert_eq!(
        router.dispatch(Method::Get, "/api/v1"),
        Some("early".to_owned())
    );
    assert!(log.events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn middleware_can_mutate_requests_and_short_circuit() {
    let mut router = Router::new();
    router.use_middleware(|next| {
        HttpHandler::new(move |mut req, params| {
            if req.headers().contains_key(header::AUTHORIZATION) {
                *req.uri_mut() = "/rewritten".parse().unwrap();
                req.extensions_mut().insert(42_u32);
                next.call(req, params)
            } else {
                Box::pin(async {
                    Response::builder()
                        .status(StatusCode::UNAUTHORIZED)
                        .body(Body::empty())
                        .unwrap()
                })
            }
        })
    });
    router
        .route(
            Method::Get,
            "/users/:id",
            HttpHandler::sync(|req, params| {
                assert_eq!(req.extensions().get::<u32>(), Some(&42));
                assert_eq!(req.uri().path(), "/rewritten");
                Response::new(params.get("id").unwrap().to_owned().into())
            }),
        )
        .unwrap();

    let mut req = request(HttpMethod::GET, "/users/7");
    assert_eq!(
        router
            .serve(request(HttpMethod::GET, "/users/7"))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    req.headers_mut()
        .insert(header::AUTHORIZATION, "example".parse().unwrap());
    assert_eq!(body(router.serve(req).await).await, "7");
}

#[test]
fn invalid_group_routes_and_duplicate_endpoints_leave_registrations_unchanged() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let mut router = Router::new();
    router.use_middleware({
        let invoked = invoked.clone();
        move |next| {
            invoked.fetch_add(1, Ordering::Relaxed);
            next
        }
    });
    assert!(matches!(
        router.group("/a/*rest/more"),
        Err(RouteError::WildcardNotLast)
    ));
    let mut group = router.group("/api/:id").unwrap();
    let endpoint = HttpHandler::sync(|_, _| Response::new(Body::empty()));
    assert_eq!(
        group.route(Method::Get, "no-slash", endpoint.clone()),
        Err(RouteError::InvalidPath)
    );
    assert_eq!(
        group.route(Method::Get, "/*id", endpoint.clone()),
        Err(RouteError::DuplicateParameterName("id".to_owned()))
    );
    group.route(Method::Get, "/", endpoint).unwrap();

    assert_eq!(
        router.insert(Method::Get, "//api/:other//", |_| String::new()),
        Err(RouteError::DuplicateRoute)
    );
    assert_eq!(
        router.insert(Method::Get, "/a?b", |_| String::new()),
        Err(RouteError::InvalidPathCharacter('?'))
    );
    assert_eq!(
        router.insert(Method::Get, "/a#b", |_| String::new()),
        Err(RouteError::InvalidPathCharacter('#'))
    );
    assert_eq!(
        router.insert(Method::Get, "/a\0b", |_| String::new()),
        Err(RouteError::InvalidPathCharacter('\0'))
    );
    assert_eq!(invoked.load(Ordering::Relaxed), 1);
    assert!(router.contains(Method::Get, "/api/42/"));
    assert!(router.handler(Method::Get, "/api/42/").is_none());
    assert!(router.dispatch(Method::Get, "/api/42/").is_none());
    let params = router.recognize(Method::Get, "//api/42/").unwrap();
    assert!(params.iter().eq([("id", "42")]));
}

#[tokio::test]
async fn one_router_handles_overlapping_requests() {
    let mut router = Router::new();
    router
        .route(
            Method::Get,
            "/users/:id",
            HttpHandler::new(|_, params| {
                Box::pin(async move {
                    let id = params.get("id").unwrap();
                    tokio::task::yield_now().await;
                    Response::new(id.to_owned().into())
                })
            }),
        )
        .unwrap();

    let router = Arc::new(router);
    let tasks: Vec<_> = (0..32)
        .map(|id| {
            let router = router.clone();
            tokio::spawn(async move {
                let response = router
                    .serve(request(HttpMethod::GET, &format!("/users/{id}")))
                    .await;
                assert_eq!(body(response).await, id.to_string());
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
}

#[tokio::test]
async fn late_middleware_reaches_promoted_children_and_wildcards() {
    let mut router = Router::new();
    for i in 0..64 {
        router
            .insert(Method::Get, &format!("/items/{i}"), |_| "static".into())
            .unwrap();
    }
    router
        .insert(Method::Get, "/items/:id", |_| "parameter".into())
        .unwrap();
    router
        .insert(Method::Get, "/items/*rest", |_| "wildcard".into())
        .unwrap();
    router.use_middleware(|next| {
        HttpHandler::new(move |req, params| {
            let result = next.call(req, params);
            Box::pin(async move {
                let mut response = result.await;
                response
                    .headers_mut()
                    .insert("x-layer", "late".parse().unwrap());
                response
            })
        })
    });

    for (path, expected) in [
        ("/items/63", "static"),
        ("/items/64", "parameter"),
        ("/items/63/details", "wildcard"),
    ] {
        let response = router.serve(request(HttpMethod::GET, path)).await;
        assert_eq!(response.headers()["x-layer"], "late");
        assert_eq!(body(response).await, expected);
    }
}

#[test]
fn matches_deep_static_routes_and_literal_dot_segments() {
    let mut router = Router::new();
    let path = "/segment".repeat(256);
    router
        .insert(Method::Get, &path, |_| String::new())
        .unwrap();
    router
        .insert(Method::Get, "/bar/../café", |_| String::new())
        .unwrap();
    assert!(router.recognize(Method::Get, &path).unwrap().is_empty());
    assert!(router.contains(Method::Get, "//bar/..//café/"));
    assert!(!router.contains(Method::Get, "/café"));
    assert!(!router.contains(Method::Get, "/bar/../CAFÉ"));
}

#[tokio::test]
async fn streaming_body_keeps_data_and_trailers() {
    let mut router = Router::new();
    router
        .route(
            Method::Post,
            "/echo",
            HttpHandler::sync(|req, _| Response::new(req.into_body())),
        )
        .unwrap();

    let mut trailers = sux::HeaderMap::new();
    trailers.insert("x-checksum", "123".parse().unwrap());
    let stream = http_body_util::Full::new(Bytes::from_static(b"streamed"))
        .with_trailers(std::future::ready(Some(Ok(trailers))));
    let mut req = request(HttpMethod::POST, "/echo");
    *req.body_mut() = Body::new(stream);
    let response = router.serve(req).await;
    let collected = response.into_body().collect().await.unwrap();
    assert_eq!(collected.trailers().unwrap()["x-checksum"], "123");
    assert_eq!(collected.to_bytes(), "streamed");
}
