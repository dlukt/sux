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
    parameter: Option<Box<Node>>,
    handler: Option<Box<Handler>>,
}
impl Node {
    fn find(&self, mut segments: std::str::Split<'_, char>) -> Option<&Self> {
        let Some(segment) = segments.find(|s| !s.is_empty()) else {
            return self.handler.is_some().then_some(self);
        };

        if let Some(child) = self.children.get(segment) {
            if let Some(found) = child.find(segments.clone()) {
                return Some(found);
            }
        }

        self.parameter.as_deref()?.find(segments)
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
        handler: impl Fn() -> String + Send + Sync + 'static,
    ) {
        let mut node = self.roots.entry(method).or_default();

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            if segment.starts_with(':') {
                node = node
                    .parameter
                    .get_or_insert_with(|| Box::new(Node::default()))
                    .as_mut();
            } else {
                node = node.children.entry(segment.to_string()).or_default();
            }
        }

        node.handler = Some(Box::new(handler));
    }

    pub fn contains(&self, method: Method, path: &str) -> bool {
        self.find(method, path)
            .is_some_and(|node| node.handler.is_some())
    }

    fn find(&self, method: Method, path: &str) -> Option<&Node> {
        self.roots.get(&method)?.find(path.split('/'))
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
