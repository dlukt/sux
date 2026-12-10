use std::collections::HashMap;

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

#[derive(Debug, PartialEq, Eq)]
pub enum RouteError {
    InvalidPath,
    EmptyParameterName,
    DuplicateParameterName(String),
    WildcardNotLast,
    DuplicateRoute,
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPath => write!(f, "Path must start with '/'"),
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

    fn pop(&mut self) -> Option<&'a str> {
        if let Some(value) = self.overflow.pop() {
            return Some(value);
        }

        if self.inline_len == 0 {
            return None;
        }

        self.inline_len -= 1;

        Some(self.inline[self.inline_len])
    }

    fn iter(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.inline[..self.inline_len]
            .iter()
            .chain(self.overflow.iter())
            .copied()
    }
}

pub struct Params<'a> {
    names: &'a [String],
    values: ParamValues<'a, INLINE_PARAMS>,
}

impl<'a> Params<'a> {
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.names
            .iter()
            .zip(self.values.iter())
            .find_map(|(key, value)| (key == name).then_some(value))
    }
}

pub type Handler = dyn Fn(&Params<'_>) -> String + Send + Sync + 'static;

const CHILDREN_THRESHOLD: usize = 16;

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
        if let Self::Small(children) = self {
            if children.len() >= CHILDREN_THRESHOLD
                && !children.iter().any(|(key, _)| key == segment)
            {
                let previous = std::mem::take(children);

                *self = Self::Large(previous.into_iter().collect());
            }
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
    parameter_names: Vec<String>,
    handler: Option<Box<Handler>>,
}

impl Node {
    fn find<'path>(
        &self,
        path: &'path str,
        values: &mut ParamValues<'path, INLINE_PARAMS>,
    ) -> Option<&Self> {
        let path = path.trim_start_matches('/');

        if path.is_empty() {
            return self.handler.is_some().then_some(self);
        }

        let (segment, rest) = path.split_once('/').unwrap_or((path, ""));

        if let Some(child) = self.children.get(segment) {
            if let Some(found) = child.find(rest, values) {
                return Some(found);
            }
        }

        if let Some(child) = self.parameter.as_deref() {
            values.push(segment);

            if let Some(found) = child.find(rest, values) {
                return Some(found);
            }

            let _ = values.pop();
        }

        if let Some(child) = self.wildcard.as_deref() {
            if child.handler.is_some() {
                values.push(path);
                return Some(child);
            }
        }

        None
    }
}
pub struct Router {
    roots: HashMap<Method, Node>,
}
impl Router {
    pub fn new() -> Self {
        Self {
            roots: HashMap::new(),
        }
    }

    pub fn insert(
        &mut self,
        method: Method,
        path: &str,
        handler: impl Fn(&Params<'_>) -> String + Send + Sync + 'static,
    ) -> Result<(), RouteError> {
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

        node.parameter_names = names;
        node.handler = Some(Box::new(handler));

        Ok(())
    }

    pub fn contains(&self, method: Method, path: &str) -> bool {
        self.find(method, path).is_some()
    }

    fn find<'path>(
        &self,
        method: Method,
        path: &'path str,
    ) -> Option<(&Node, ParamValues<'path, INLINE_PARAMS>)> {
        let mut values = ParamValues::new();

        let node = self.roots.get(&method)?.find(path, &mut values)?;

        Some((node, values))
    }

    pub fn handler(&self, method: Method, path: &str) -> Option<&Handler> {
        self.find(method, path)?.0.handler.as_deref()
    }

    pub fn dispatch(&self, method: Method, path: &str) -> Option<String> {
        let (node, values) = self.find(method, path)?;

        let params = Params {
            names: &node.parameter_names,
            values,
        };

        let handler = node.handler.as_deref()?;

        Some(handler(&params))
    }

    fn validate_path(path: &str) -> Result<Vec<String>, RouteError> {
        if !path.starts_with('/') {
            return Err(RouteError::InvalidPath);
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
