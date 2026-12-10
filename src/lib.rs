//! A segment-based HTTP router with borrowed path parameters and precomputed middleware.
//!
#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod body;
mod server;

use std::collections::HashMap;

pub use body::{Body, BoxError};
pub use bytes::Bytes;
pub use http::{self, HeaderMap, StatusCode, Uri, header};
pub use server::{Group, HttpHandler, Request, Response, ResponseFuture};
use server::{Middleware, Route};

/// HTTP methods supported by the routing trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
    Options,
    Connect,
    Trace,
}

/// An invalid route pattern or a conflicting registration.
#[derive(Debug, PartialEq, Eq)]
pub enum RouteError {
    /// The pattern does not begin with a slash.
    InvalidPath,
    /// The pattern contains a query, fragment, space, or ASCII control character.
    InvalidPathCharacter(char),
    /// A parameter or wildcard has no name.
    EmptyParameterName,
    /// A pattern uses the same capture name more than once.
    DuplicateParameterName(String),
    /// A wildcard is followed by another nonempty segment.
    WildcardNotLast,
    /// The method already has a route with this shape.
    DuplicateRoute,
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPath => write!(f, "Path must start with '/'"),
            Self::InvalidPathCharacter(ch) => write!(f, "Invalid path character: {ch:?}"),
            Self::EmptyParameterName => write!(f, "Parameter name must not be empty"),
            Self::DuplicateParameterName(name) => write!(f, "Duplicate parameter name: {name}"),
            Self::WildcardNotLast => write!(f, "Wildcard must be the last segment"),
            Self::DuplicateRoute => write!(f, "Route already exists"),
        }
    }
}

impl std::error::Error for RouteError {}

const INLINE_PARAMS: usize = 8;

struct ParamValues<'a, const N: usize> {
    inline: [&'a str; N],
    inline_len: usize,
    overflow: Vec<&'a str>,
}

impl<'a, const N: usize> ParamValues<'a, N> {
    fn new() -> Self {
        Self {
            inline: [""; N],
            inline_len: 0,
            overflow: Vec::new(),
        }
    }

    fn push(&mut self, value: &'a str) {
        if self.inline_len < N {
            self.inline[self.inline_len] = value;
            self.inline_len += 1;
        } else {
            self.overflow.push(value);
        }
    }

    #[cfg(test)]
    fn pop(&mut self) -> Option<&'a str> {
        let value = self.iter().last()?;
        self.truncate(self.len() - 1);
        Some(value)
    }

    fn len(&self) -> usize {
        self.inline_len + self.overflow.len()
    }

    fn truncate(&mut self, len: usize) {
        self.inline_len = self.inline_len.min(len);
        self.overflow.truncate(len.saturating_sub(N));
    }

    fn iter(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.inline[..self.inline_len]
            .iter()
            .chain(self.overflow.iter())
            .copied()
    }
}

/// Named captures borrowed from the matched path and route pattern.
pub struct Params<'a> {
    names: &'a [String],
    values: ParamValues<'a, INLINE_PARAMS>,
}

impl<'a> Params<'a> {
    fn empty() -> Self {
        Self {
            names: &[],
            values: ParamValues::new(),
        }
    }

    /// Returns the matched value for a parameter or wildcard.
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.iter()
            .find_map(|(key, value)| (key == name).then_some(value))
    }

    /// Returns the number of captured values.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Returns whether there are no captured values.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Iterates over captures in pattern order.
    pub fn iter(&self) -> impl Iterator<Item = (&'a str, &'a str)> + '_ {
        self.names
            .iter()
            .map(String::as_str)
            .zip(self.values.iter())
    }
}

/// A synchronous text handler registered with [`Router::insert`].
pub type Handler = dyn Fn(&Params<'_>) -> String + Send + Sync + 'static;

const CHILDREN_THRESHOLD: usize = 12;

enum Children {
    Small(Vec<(String, Node)>),
    Large(HashMap<String, Node>),
}

impl Default for Children {
    fn default() -> Self {
        Self::Small(Vec::new())
    }
}

impl Children {
    fn get(&self, segment: &str) -> Option<&Node> {
        match self {
            Self::Small(children) => children
                .iter()
                .find(|(key, _)| key == segment)
                .map(|(_, node)| node),

            Self::Large(children) => children.get(segment),
        }
    }

    fn get_or_insert(&mut self, segment: &str) -> &mut Node {
        if let Self::Small(children) = self
            && children.len() >= CHILDREN_THRESHOLD
            && !children.iter().any(|(key, _)| key == segment)
        {
            let previous = std::mem::take(children);
            *self = Self::Large(previous.into_iter().collect());
        }

        match self {
            Self::Small(children) => {
                if let Some(index) = children.iter().position(|(key, _)| key == segment) {
                    return &mut children[index].1;
                }

                children.push((segment.to_string(), Node::default()));

                &mut children.last_mut().unwrap().1
            }

            Self::Large(children) => children.entry(segment.to_string()).or_default(),
        }
    }
}

#[derive(Default)]
struct Node {
    children: Children,
    parameter: Option<Box<Node>>,
    wildcard: Option<Box<Node>>,
    handler: Option<Box<Route>>,
}

impl Node {
    fn find<'path, const N: usize>(
        &self,
        mut path: &'path str,
        values: &mut ParamValues<'path, N>,
    ) -> Option<&Route> {
        let mut node = self;
        loop {
            path = path.trim_start_matches('/');
            if path.is_empty() {
                return node.handler.as_deref();
            }
            let (segment, rest) = path.split_once('/').unwrap_or((path, ""));

            if let Some(child) = node.children.get(segment) {
                if node.parameter.is_none() && node.wildcard.is_none() {
                    node = child;
                    path = rest;
                    continue;
                }
                let checkpoint = values.len();
                if let Some(found) = child.find(rest, values) {
                    return Some(found);
                }
                values.truncate(checkpoint);
            }

            if let Some(child) = node.parameter.as_deref() {
                let checkpoint = values.len();
                values.push(segment);
                if node.wildcard.is_none() {
                    node = child;
                    path = rest;
                    continue;
                }
                if let Some(found) = child.find(rest, values) {
                    return Some(found);
                }
                values.truncate(checkpoint);
            }

            let route = node.wildcard.as_deref()?.handler.as_deref()?;
            values.push(path);
            return Some(route);
        }
    }
}

/// A router with separate method trees, shared by text and HTTP handlers.
pub struct Router {
    roots: HashMap<Method, Node>,
    middleware: Vec<Middleware>,
    not_found: Option<HttpHandler>,
    method_not_allowed: Option<HttpHandler>,
    check_method_not_allowed: bool,
    automatic_head: bool,
    automatic_options: bool,
}

impl Default for Router {
    fn default() -> Self {
        Self::new()
    }
}

impl Router {
    /// Creates an empty router with cross-method checks enabled.
    pub fn new() -> Self {
        Self {
            roots: HashMap::new(),
            middleware: Vec::new(),
            not_found: None,
            method_not_allowed: None,
            check_method_not_allowed: true,
            automatic_head: false,
            automatic_options: false,
        }
    }

    /// Registers a synchronous text handler, also served as HTTP plain text.
    ///
    /// Returns a [`RouteError`] if the pattern is invalid or already registered.
    pub fn insert(
        &mut self,
        method: Method,
        path: &str,
        handler: impl Fn(&Params<'_>) -> String + Send + Sync + 'static,
    ) -> Result<(), RouteError> {
        self.register(method, path, Route::text(handler))
    }

    fn register(&mut self, method: Method, path: &str, mut route: Route) -> Result<(), RouteError> {
        let names = Self::validate_path(path)?;

        let mut node = self.roots.entry(method).or_default();

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            if segment.starts_with(':') {
                node = node
                    .parameter
                    .get_or_insert_with(|| Box::new(Node::default()))
                    .as_mut();
            } else if segment.starts_with('*') {
                node = node
                    .wildcard
                    .get_or_insert_with(|| Box::new(Node::default()))
                    .as_mut();
            } else {
                node = node.children.get_or_insert(segment);
            }
        }

        if node.handler.is_some() {
            return Err(RouteError::DuplicateRoute);
        }

        route.parameter_names = names;
        route.compose(&self.middleware);
        node.handler = Some(Box::new(route));

        Ok(())
    }

    /// Checks for a matching registration for this exact method.
    pub fn contains(&self, method: Method, path: &str) -> bool {
        self.find(method, path, &mut ParamValues::new()).is_some()
    }

    fn find<'path>(
        &self,
        method: Method,
        path: &'path str,
        values: &mut ParamValues<'path, INLINE_PARAMS>,
    ) -> Option<&Route> {
        self.roots.get(&method)?.find(path, values)
    }

    /// Returns captures for a matching registration without calling its handler.
    pub fn recognize<'a>(&'a self, method: Method, path: &'a str) -> Option<Params<'a>> {
        let mut values = ParamValues::new();
        let route = self.find(method, path, &mut values)?;
        Some(Params {
            names: &route.parameter_names,
            values,
        })
    }

    /// Returns the synchronous text handler at a matching registration, if any.
    pub fn handler(&self, method: Method, path: &str) -> Option<&Handler> {
        self.find(method, path, &mut ParamValues::new())?
            .text_handler()
    }

    /// Calls a matching text handler directly, outside the HTTP middleware chain.
    pub fn dispatch(&self, method: Method, path: &str) -> Option<String> {
        let mut values = ParamValues::new();
        let route = self.find(method, path, &mut values)?;

        let params = Params {
            names: &route.parameter_names,
            values,
        };

        let handler = route.text_handler()?;

        Some(handler(&params))
    }

    fn validate_path(path: &str) -> Result<Vec<String>, RouteError> {
        if !path.starts_with('/') {
            return Err(RouteError::InvalidPath);
        }
        if let Some(ch) = path
            .chars()
            .find(|&ch| matches!(ch, ' ' | '?' | '#') || ch.is_ascii_control())
        {
            return Err(RouteError::InvalidPathCharacter(ch));
        }

        let mut names: Vec<String> = Vec::new();

        let mut segments = path.split('/').filter(|s| !s.is_empty()).peekable();

        while let Some(segment) = segments.next() {
            let name = if let Some(name) = segment.strip_prefix(':') {
                name
            } else if let Some(name) = segment.strip_prefix('*') {
                if segments.peek().is_some() {
                    return Err(RouteError::WildcardNotLast);
                }

                name
            } else {
                continue;
            };

            if name.is_empty() {
                return Err(RouteError::EmptyParameterName);
            }

            if names.iter().any(|existing| existing == name) {
                return Err(RouteError::DuplicateParameterName(name.to_string()));
            }

            names.push(name.to_string());
        }

        Ok(names)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod thresholds;
