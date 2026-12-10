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

pub type Handler = dyn Fn() -> String + Send + Sync + 'static;

#[derive(Default)]
struct Node {
    children: HashMap<String, Node>,
    handler: Option<Box<Handler>>,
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
        handler: impl Fn() -> String + Send + Sync + 'static,
    ) {
        let mut node = self.roots.entry(method).or_default();

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            node = node.children.entry(segment.to_string()).or_default();
        }

        node.handler = Some(Box::new(handler));
    }

    pub fn contains(&self, method: Method, path: &str) -> bool {
        self.find(method, path)
            .is_some_and(|node| node.handler.is_some())
    }

    fn find(&self, method: Method, path: &str) -> Option<&Node> {
        let mut node = self.roots.get(&method)?;

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            node = node.children.get(segment)?;
        }

        Some(node)
    }

    pub fn handler(&self, method: Method, path: &str) -> Option<&Handler> {
        self.find(method, path)?.handler.as_deref()
    }

    pub fn dispatch(&self, method: Method, path: &str) -> Option<String> {
        let handler = self.handler(method, path)?;
        Some(handler())
    }
}

#[cfg(test)]
mod tests;
