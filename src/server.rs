use std::{future::Future, pin::Pin, sync::Arc};

use http::{HeaderValue, Method as HttpMethod, StatusCode, header};
use http_body::Body as _;

use crate::{
    Body, Children, Handler, INLINE_PARAMS, Method, ParamValues, Params, RouteError, Router,
};

/// An HTTP request with a buffered or streaming body.
pub type Request<B = Body> = http::Request<B>;

/// An HTTP response with a buffered or streaming body.
pub type Response<B = Body> = http::Response<B>;

/// A handler future that can borrow route parameters across await points.
pub type ResponseFuture<'a> = Pin<Box<dyn Future<Output = Response> + Send + 'a>>;

type Serve = dyn for<'a> Fn(Request, &'a Params<'a>) -> ResponseFuture<'a> + Send + Sync;

/// A shareable HTTP handler. Middleware wraps this type and can call it with
/// the original or a modified request.
#[derive(Clone)]
pub struct HttpHandler(Arc<Serve>);

impl HttpHandler {
    /// Creates an async handler. Return `Box::pin(async move { ... })` from the closure.
    pub fn new(
        handler: impl for<'a> Fn(Request, &'a Params<'a>) -> ResponseFuture<'a> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(handler))
    }

    /// Creates a synchronous HTTP handler.
    pub fn sync(
        handler: impl Fn(Request, &Params<'_>) -> Response + Send + Sync + 'static,
    ) -> Self {
        Self::new(move |request, params| Box::pin(std::future::ready(handler(request, params))))
    }

    /// Calls the handler with a request and its matched captures.
    pub fn call<'a>(&self, request: Request, params: &'a Params<'a>) -> ResponseFuture<'a> {
        (self.0)(request, params)
    }
}

pub(super) type Middleware = Arc<dyn Fn(HttpHandler) -> HttpHandler + Send + Sync>;

enum Endpoint {
    Text(Arc<Handler>),
    Http(HttpHandler),
}

pub(super) struct Route {
    pub(super) parameter_names: Vec<String>,
    endpoint: Endpoint,
    middleware: Vec<Middleware>,
    composed: Option<HttpHandler>,
}

impl Route {
    pub(super) fn text(handler: impl Fn(&Params<'_>) -> String + Send + Sync + 'static) -> Self {
        Self::new(Endpoint::Text(Arc::new(handler)), &[])
    }

    fn http(handler: HttpHandler, middleware: &[Middleware]) -> Self {
        Self::new(Endpoint::Http(handler), middleware)
    }

    fn new(endpoint: Endpoint, middleware: &[Middleware]) -> Self {
        Self {
            parameter_names: Vec::new(),
            endpoint,
            middleware: middleware.to_vec(),
            composed: None,
        }
    }

    pub(super) fn text_handler(&self) -> Option<&Handler> {
        match &self.endpoint {
            Endpoint::Text(handler) => Some(handler.as_ref()),
            Endpoint::Http(_) => None,
        }
    }

    pub(super) fn compose(&mut self, global: &[Middleware]) {
        if global.is_empty() && self.middleware.is_empty() {
            return;
        }

        let mut handler = match &self.endpoint {
            Endpoint::Http(handler) => handler.clone(),
            Endpoint::Text(handler) => {
                let handler = handler.clone();
                HttpHandler::sync(move |_, params| text(StatusCode::OK, handler(params).into()))
            }
        };
        for wrap in self.middleware.iter().rev().chain(global.iter().rev()) {
            handler = wrap(handler);
        }
        self.composed = Some(handler);
    }

    async fn serve(&self, request: Request, params: &Params<'_>) -> Response {
        if let Some(handler) = &self.composed {
            return handler.call(request, params).await;
        }
        match &self.endpoint {
            Endpoint::Text(handler) => text(StatusCode::OK, handler(params).into()),
            Endpoint::Http(handler) => handler.call(request, params).await,
        }
    }
}

impl Router {
    /// Registers an HTTP handler for a method and path pattern.
    ///
    /// Returns a [`RouteError`] if the pattern is invalid or already registered.
    pub fn route(
        &mut self,
        method: Method,
        path: &str,
        handler: HttpHandler,
    ) -> Result<(), RouteError> {
        self.register(method, path, Route::http(handler, &[]))
    }

    /// Adds global middleware to existing and future routes.
    /// The first middleware added is the outermost wrapper.
    pub fn use_middleware(
        &mut self,
        wrap: impl Fn(HttpHandler) -> HttpHandler + Send + Sync + 'static,
    ) {
        self.middleware.push(Arc::new(wrap));

        let mut pending: Vec<_> = self.roots.values_mut().collect();
        while let Some(node) = pending.pop() {
            if let Some(route) = &mut node.handler {
                route.compose(&self.middleware);
            }
            pending.extend(node.parameter.as_deref_mut());
            pending.extend(node.wildcard.as_deref_mut());
            match &mut node.children {
                Children::Small(children) => {
                    pending.extend(children.iter_mut().map(|(_, node)| node))
                }
                Children::Large(children) => pending.extend(children.values_mut()),
            }
        }
    }

    /// Creates a route group with a shared path prefix.
    pub fn group(&mut self, prefix: &str) -> Result<Group<'_>, RouteError> {
        Group::new(self, "", prefix, Vec::new())
    }

    /// Sets the handler called when no route matches. It receives empty captures.
    pub fn set_not_found(&mut self, handler: HttpHandler) {
        self.not_found = Some(handler);
    }

    /// Sets the handler called when the path matches under a different method.
    /// It receives empty captures.
    pub fn set_method_not_allowed(&mut self, handler: HttpHandler) {
        self.method_not_allowed = Some(handler);
    }

    /// Enables or disables probing other methods for a 405 response instead of a 404.
    pub fn enable_method_not_allowed_check(&mut self, enabled: bool) {
        self.check_method_not_allowed = enabled;
    }

    /// Lets HEAD fall back to a matching GET route. Disabled by default.
    /// The GET handler receives the original HEAD request.
    pub fn enable_automatic_head(&mut self, enabled: bool) {
        self.automatic_head = enabled;
    }

    /// Enables automatic 204 OPTIONS responses with an Allow header for known
    /// paths and for `OPTIONS *`. Explicit OPTIONS routes take precedence.
    pub fn enable_automatic_options(&mut self, enabled: bool) {
        self.automatic_options = enabled;
    }

    /// Routes an HTTP request using its URI path and method.
    ///
    /// The raw URI path supplies the borrowed captures. HEAD responses, including
    /// error responses, retain their headers and have an empty body.
    pub async fn serve(&self, request: Request) -> Response {
        let uri = request.uri().clone();
        let path = uri.path();
        let method = request.method();
        let head = method == HttpMethod::HEAD;
        let mut response = if path.starts_with('/') {
            let mut values = ParamValues::new();
            let matched = Method::from_http(method)
                .and_then(|method| self.find(method, path, &mut values))
                .or_else(|| {
                    if head && self.automatic_head {
                        values.truncate(0);
                        self.find(Method::Get, path, &mut values)
                    } else {
                        None
                    }
                });
            if let Some(route) = matched {
                let params = Params {
                    names: &route.parameter_names,
                    values,
                };
                route.serve(request, &params).await
            } else {
                self.unmatched(request, path).await
            }
        } else if path == "*" && method == HttpMethod::OPTIONS && self.automatic_options {
            options_response(self.allow_header(None))
        } else {
            self.not_found(request).await
        };
        if head {
            strip_body(&mut response);
        }
        response
    }

    async fn unmatched(&self, request: Request, path: &str) -> Response {
        let automatic_options = self.automatic_options && request.method() == HttpMethod::OPTIONS;
        if self.check_method_not_allowed || automatic_options {
            let allow = self.allow_header(Some(path));
            if let Some(allow) = allow {
                if automatic_options {
                    return options_response(Some(allow));
                }
                let mut response = match &self.method_not_allowed {
                    Some(handler) => handler.call(request, &Params::empty()).await,
                    None => text(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed".into()),
                };
                if response.status() == StatusCode::METHOD_NOT_ALLOWED {
                    response.headers_mut().entry(header::ALLOW).or_insert(allow);
                }
                return response;
            }
        }
        self.not_found(request).await
    }

    async fn not_found(&self, request: Request) -> Response {
        match &self.not_found {
            Some(handler) => handler.call(request, &Params::empty()).await,
            None => text(StatusCode::NOT_FOUND, "404 page not found\n".into()),
        }
    }

    fn allow_header(&self, path: Option<&str>) -> Option<HeaderValue> {
        let mut matched = 0;
        let mut values = ParamValues::<INLINE_PARAMS>::new();
        for (&method, root) in &self.roots {
            values.truncate(0);
            if path.is_none_or(|path| root.find(path, &mut values).is_some()) {
                matched |= method.bit();
            }
        }
        if matched == 0 && path.is_some() {
            return None;
        }
        if self.automatic_head && matched & Method::Get.bit() != 0 {
            matched |= Method::Head.bit();
        }
        if self.automatic_options {
            matched |= Method::Options.bit();
        }
        let mut allow = String::new();
        for method in Method::ALL {
            if matched & method.bit() != 0 {
                if !allow.is_empty() {
                    allow.push_str(", ");
                }
                allow.push_str(method.as_str());
            }
        }
        Some(HeaderValue::try_from(allow).expect("HTTP method names are valid header values"))
    }

    /// Converts the router into a cloneable Hyper 1 service.
    ///
    /// Clones share the same router. Hyper controls the transport and runtime.
    #[cfg(feature = "hyper")]
    pub fn into_hyper(
        self,
    ) -> impl hyper::service::Service<
        http::Request<hyper::body::Incoming>,
        Response = Response,
        Error = std::convert::Infallible,
        Future: Send + 'static,
    > + Clone {
        let router = Arc::new(self);
        hyper::service::service_fn(move |request: http::Request<hyper::body::Incoming>| {
            let router = router.clone();
            async move {
                let request = request.map(|body| {
                    if body.is_end_stream() {
                        Body::empty()
                    } else {
                        Body::new(body)
                    }
                });
                Ok(router.serve(request).await)
            }
        })
    }
}

/// A registration scope that prefixes routes and supplies group middleware.
pub struct Group<'a> {
    router: &'a mut Router,
    prefix: String,
    middleware: Vec<Middleware>,
}

impl<'a> Group<'a> {
    fn new(
        router: &'a mut Router,
        parent: &str,
        prefix: &str,
        middleware: Vec<Middleware>,
    ) -> Result<Self, RouteError> {
        let prefix = format!("{parent}/{}", prefix.trim_start_matches('/'));
        Router::validate_path(&prefix)?;
        Ok(Self {
            router,
            prefix,
            middleware,
        })
    }

    /// Creates a nested group that inherits this group's middleware.
    pub fn group(&mut self, prefix: &str) -> Result<Group<'_>, RouteError> {
        Group::new(self.router, &self.prefix, prefix, self.middleware.clone())
    }

    /// Adds middleware to later registrations in this group and its subgroups.
    pub fn use_middleware(
        &mut self,
        wrap: impl Fn(HttpHandler) -> HttpHandler + Send + Sync + 'static,
    ) {
        self.middleware.push(Arc::new(wrap));
    }

    /// Registers an HTTP route relative to the group prefix.
    pub fn route(
        &mut self,
        method: Method,
        path: &str,
        handler: HttpHandler,
    ) -> Result<(), RouteError> {
        self.register(method, path, Route::http(handler, &self.middleware))
    }

    /// Registers a synchronous text route relative to the group prefix.
    pub fn insert(
        &mut self,
        method: Method,
        path: &str,
        handler: impl Fn(&Params<'_>) -> String + Send + Sync + 'static,
    ) -> Result<(), RouteError> {
        self.register(
            method,
            path,
            Route::new(Endpoint::Text(Arc::new(handler)), &self.middleware),
        )
    }

    fn register(&mut self, method: Method, path: &str, route: Route) -> Result<(), RouteError> {
        if !path.starts_with('/') {
            return Err(RouteError::InvalidPath);
        }
        self.router
            .register(method, &format!("{}{path}", self.prefix), route)
    }
}

impl Method {
    const ALL: [Self; 9] = [
        Self::Get,
        Self::Head,
        Self::Post,
        Self::Put,
        Self::Patch,
        Self::Delete,
        Self::Options,
        Self::Connect,
        Self::Trace,
    ];

    fn bit(self) -> u16 {
        1 << (self as u8)
    }

    fn from_http(method: &HttpMethod) -> Option<Self> {
        match *method {
            HttpMethod::GET => Some(Self::Get),
            HttpMethod::HEAD => Some(Self::Head),
            HttpMethod::POST => Some(Self::Post),
            HttpMethod::PUT => Some(Self::Put),
            HttpMethod::PATCH => Some(Self::Patch),
            HttpMethod::DELETE => Some(Self::Delete),
            HttpMethod::OPTIONS => Some(Self::Options),
            HttpMethod::CONNECT => Some(Self::Connect),
            HttpMethod::TRACE => Some(Self::Trace),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Options => "OPTIONS",
            Self::Connect => "CONNECT",
            Self::Trace => "TRACE",
        }
    }
}

fn text(status: StatusCode, body: Body) -> Response {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn options_response(allow: Option<HeaderValue>) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    if let Some(allow) = allow {
        response.headers_mut().insert(header::ALLOW, allow);
    }
    response
}

fn strip_body(response: &mut Response) {
    let status = response.status();
    if !status.is_informational()
        && !matches!(
            status,
            StatusCode::NO_CONTENT | StatusCode::RESET_CONTENT | StatusCode::NOT_MODIFIED
        )
        && !response.headers().contains_key(header::TRANSFER_ENCODING)
        && let Some(len) = response.body().size_hint().exact()
    {
        response
            .headers_mut()
            .entry(header::CONTENT_LENGTH)
            .or_insert(HeaderValue::from(len));
    }
    *response.body_mut() = Body::empty();
}
