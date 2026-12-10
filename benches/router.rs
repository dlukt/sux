use std::{
    future::Future,
    hint::black_box,
    pin::pin,
    task::{Context, Poll, Waker},
};

use axum::{body::Body as AxumBody, extract::RawPathParams, middleware, routing::get};
use sux::{
    Body, HttpHandler, Method, Request, Response, Router, StatusCode, Uri,
    http::Method as HttpMethod,
};
use tower_service::Service;

mod support;

struct Case {
    name: &'static str,
    routes: Vec<(String, String)>,
    paths: Vec<String>,
    captures: &'static [&'static str],
    method: HttpMethod,
    status: StatusCode,
    middleware: usize,
}

impl Case {
    fn new(
        name: &'static str,
        routes: &[(&str, &str)],
        path: &str,
        captures: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            routes: routes
                .iter()
                .map(|&(sux, braces)| (sux.into(), braces.into()))
                .collect(),
            paths: vec![path.into()],
            captures,
            method: HttpMethod::GET,
            status: StatusCode::OK,
            middleware: 0,
        }
    }

    fn accepts_get(&self) -> bool {
        self.status == StatusCode::OK
    }
}

fn cases() -> Vec<Case> {
    let mut middleware = Case::new("middleware (2)", &[("/", "/")], "/", &[]);
    middleware.middleware = 2;

    let mut not_found = Case::new("not found", &[("/", "/")], "/missing", &[]);
    not_found.status = StatusCode::NOT_FOUND;

    let mut method_not_allowed = Case::new(
        "method not allowed",
        &[("/items/:id", "/items/{id}")],
        "/items/7",
        &[],
    );
    method_not_allowed.method = HttpMethod::POST;
    method_not_allowed.status = StatusCode::METHOD_NOT_ALLOWED;

    let mut large = Case::new("1,000 static routes", &[], "/", &[]);
    large.routes = (0..1000)
        .map(|i| {
            let path = format!("/resource/{i}");
            (path.clone(), path)
        })
        .collect();
    large.paths = (0..257)
        .map(|i| format!("/resource/{}", i * 331 % 1000))
        .collect();

    vec![
        Case::new("static root", &[("/", "/")], "/", &[]),
        Case::new(
            "deep static",
            &[("/api/v1/users/list", "/api/v1/users/list")],
            "/api/v1/users/list",
            &[],
        ),
        Case::new(
            "one parameter",
            &[("/users/:id", "/users/{id}")],
            "/users/123",
            &["id"],
        ),
        Case::new(
            "three parameters",
            &[(
                "/users/:user/posts/:post/comments/:comment",
                "/users/{user}/posts/{post}/comments/{comment}",
            )],
            "/users/123/posts/456/comments/789",
            &["user", "post", "comment"],
        ),
        Case::new(
            "wildcard",
            &[("/files/*path", "/files/{*path}")],
            "/files/docs/api/readme.txt",
            &["path"],
        ),
        Case::new(
            "backtracking",
            &[
                ("/users/admin/settings", "/users/admin/settings"),
                ("/users/:id/profile", "/users/{id}/profile"),
            ],
            "/users/admin/profile",
            &["id"],
        ),
        large,
        middleware,
        not_found,
        method_not_allowed,
    ]
}

fn benchmark_match(case: &Case) {
    let mut sux = Router::new();
    let mut matchit = matchit::Router::new();
    for (colon, braces) in &case.routes {
        sux.insert(Method::Get, colon, |_| String::new()).unwrap();
        matchit.insert(braces, ()).unwrap();
    }
    for path in &case.paths {
        let ours = sux.recognize(Method::Get, path);
        let theirs = matchit.at(path).ok();
        assert_eq!(ours.is_some(), case.accepts_get(), "{}", case.name);
        assert_eq!(ours.is_some(), theirs.is_some(), "{}", case.name);
        if let (Some(ours), Some(theirs)) = (ours, theirs) {
            for name in case.captures {
                assert_eq!(ours.get(name), theirs.params.get(name), "{}", case.name);
            }
        }
    }
    let ours = support::median_ns(case.paths.len(), || {
        for path in &case.paths {
            let found = black_box(&sux).recognize(Method::Get, black_box(path));
            if let Some(params) = &found {
                for name in case.captures {
                    black_box(params.get(name));
                }
            }
            black_box(found);
        }
    });
    let theirs = support::median_ns(case.paths.len(), || {
        for path in &case.paths {
            let found = black_box(&matchit).at(black_box(path));
            if let Ok(found) = &found {
                for name in case.captures {
                    black_box(found.params.get(name));
                }
            }
            let _ = black_box(found);
        }
    });
    println!("{:<24} {ours:8.1} {theirs:8.1}", case.name);
}

fn ready<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("benchmark handlers complete on the first poll"),
    }
}

fn benchmark_http(case: &Case) {
    let mut sux = Router::new();
    let mut axum = axum::Router::new();
    let names = case.captures;
    for (colon, braces) in &case.routes {
        sux.route(
            Method::Get,
            colon,
            HttpHandler::new(move |_, params| {
                Box::pin(async move {
                    for name in names {
                        black_box(params.get(name).unwrap());
                    }
                    Response::new(Body::from("ok"))
                })
            }),
        )
        .unwrap();

        let axum_handler = if names.is_empty() {
            get(|| async { Response::new(AxumBody::from("ok")) })
        } else {
            get(move |params: RawPathParams| async move {
                for name in names {
                    black_box(params.iter().find(|&(key, _)| key == *name).unwrap().1);
                }
                Response::new(AxumBody::from("ok"))
            })
        };
        axum = axum.route(braces, axum_handler);
    }
    for _ in 0..case.middleware {
        sux.use_middleware(|next| {
            HttpHandler::new(move |request, params| next.call(request, params))
        });
        axum = axum.layer(middleware::from_fn(
            |request: axum::extract::Request, next: middleware::Next| async move {
                next.run(request).await
            },
        ));
    }
    let uris: Vec<Uri> = case
        .paths
        .iter()
        .map(|path| path.parse().unwrap())
        .collect();
    let request = |uri: &Uri, body| {
        let mut req = Request::new(body);
        *req.method_mut() = case.method.clone();
        *req.uri_mut() = uri.clone();
        req
    };
    let axum_request = |uri: &Uri| {
        let mut req = Request::new(AxumBody::empty());
        *req.method_mut() = case.method.clone();
        *req.uri_mut() = uri.clone();
        req
    };
    for uri in &uris {
        assert_eq!(
            ready(sux.serve(request(uri, Body::empty()))).status(),
            case.status,
            "{}",
            case.name
        );
        assert_eq!(
            ready(axum.call(axum_request(uri))).unwrap().status(),
            case.status,
            "{}",
            case.name
        );
    }
    let ours = support::median_ns(uris.len(), || {
        for uri in &uris {
            black_box(ready(
                black_box(&sux).serve(request(black_box(uri), Body::empty())),
            ));
        }
    });
    let theirs = support::median_ns(uris.len(), || {
        for uri in &uris {
            let _ = black_box(ready(
                black_box(&mut axum).call(axum_request(black_box(uri))),
            ));
        }
    });
    println!("{:<24} {ours:8.1} {theirs:8.1}", case.name);
}

fn main() {
    if cfg!(debug_assertions) || std::env::args().any(|arg| arg == "--test") {
        return;
    }
    let cases = cases();
    println!("Path match and named capture lookup (ns/lookup)");
    println!("{:<24} {:>8} {:>8}", "case", "sux", "matchit");
    for case in cases
        .iter()
        .filter(|case| case.middleware == 0 && case.method == HttpMethod::GET)
    {
        benchmark_match(case);
    }
    println!("HTTP dispatch and response construction (ns/request)");
    println!("{:<24} {:>8} {:>8}", "case", "sux", "Axum");
    for case in &cases {
        benchmark_http(case);
    }
}
