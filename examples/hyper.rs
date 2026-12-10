use hyper::server::conn::http1;
use hyper_util::rt::TokioIo;
use sux::{HttpHandler, Method, Response, Router};
use tokio::net::TcpListener;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut router = Router::new();
    router.enable_automatic_head(true);

    let mut api = router.group("/api")?;
    api.use_middleware(|next| {
        HttpHandler::new(move |request, params| {
            let response = next.call(request, params);
            Box::pin(async move {
                let mut response = response.await;
                response
                    .headers_mut()
                    .insert("x-api-version", "1".parse().unwrap());
                response
            })
        })
    });
    api.route(
        Method::Get,
        "/users/:id",
        HttpHandler::new(|_, params| {
            Box::pin(async move {
                tokio::task::yield_now().await;
                let id = params.get("id").unwrap();
                Response::new(format!("User {id}\n").into())
            })
        }),
    )?;
    router.insert(Method::Get, "/", |_| "Try /api/users/42\n".to_owned())?;

    let service = router.into_hyper();
    let listener = TcpListener::bind("127.0.0.1:8080").await?;
    println!("Listening on http://127.0.0.1:8080");
    loop {
        let (stream, _) = listener.accept().await?;
        let service = service.clone();
        tokio::spawn(async move {
            if let Err(error) = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await
            {
                eprintln!("HTTP connection failed: {error}");
            }
        });
    }
}
