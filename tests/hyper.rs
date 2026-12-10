#![cfg(feature = "hyper")]

use http_body_util::{BodyExt, Full};
use hyper::{client::conn, server::conn::http1};
use hyper_util::rt::TokioIo;
use sux::{
    Body, Bytes, HttpHandler, Method, Request, Response, Router, StatusCode,
    http::{Method as HttpMethod, header},
};
use tokio::net::{TcpListener, TcpStream};

#[tokio::test]
async fn serve_hyper_on_a_real_http1_connection() {
    let mut router = Router::new();
    router.enable_automatic_head(true);
    router.enable_automatic_options(true);
    router
        .insert(Method::Get, "/items/:id", |params| {
            format!("item {}", params.get("id").unwrap())
        })
        .unwrap();
    router
        .route(
            Method::Post,
            "/echo",
            HttpHandler::new(|req, _| {
                Box::pin(async move {
                    // Forward the incoming stream without collecting it in the handler.
                    Response::new(req.into_body())
                })
            }),
        )
        .unwrap();

    let service = router.into_hyper();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        http1::Builder::new()
            .serve_connection(TokioIo::new(stream), service.clone())
            .await
            .unwrap();
    });

    let socket = TokioIo::new(TcpStream::connect(addr).await.unwrap());
    let (mut client, connection) = conn::http1::handshake(socket).await.unwrap();
    let client_task = tokio::spawn(async move { connection.await.unwrap() });

    let bytes = Bytes::from(vec![b'x'; 40_000]);
    for (method, path, input, status, expected) in [
        (
            HttpMethod::GET,
            "/items/7",
            Bytes::new(),
            StatusCode::OK,
            Bytes::from_static(b"item 7"),
        ),
        (
            HttpMethod::HEAD,
            "/items/7",
            Bytes::new(),
            StatusCode::OK,
            Bytes::new(),
        ),
        (
            HttpMethod::POST,
            "/echo",
            bytes.clone(),
            StatusCode::OK,
            bytes,
        ),
        (
            HttpMethod::OPTIONS,
            "/items/7",
            Bytes::new(),
            StatusCode::NO_CONTENT,
            Bytes::new(),
        ),
    ] {
        let request = Request::builder()
            .method(method.clone())
            .uri(path)
            .header(header::HOST, "localhost")
            .body(Full::new(input))
            .unwrap();
        let response = client.send_request(request).await.unwrap();
        assert_eq!(response.status(), status);
        if method == HttpMethod::HEAD {
            assert_eq!(response.headers()[header::CONTENT_LENGTH], "6");
        }
        if method == HttpMethod::OPTIONS {
            assert_eq!(response.headers()[header::ALLOW], "GET, HEAD, OPTIONS");
        }
        assert_eq!(
            Body::new(response.into_body())
                .collect()
                .await
                .unwrap()
                .to_bytes(),
            expected
        );
    }
    drop(client);
    client_task.await.unwrap();
    server.await.unwrap();
}
