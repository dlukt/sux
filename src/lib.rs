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

#[derive(Default)]
struct Node {
    children: HashMap<String, Node>,
    endpoint: bool,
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

    pub fn insert(&mut self, method: Method, path: &str) {
        let mut node = self.roots.entry(method).or_default();

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            node = node.children
                .entry(segment.to_string())
                .or_default();
        }

        node.endpoint = true;
    }

    pub fn contains(&self, method: Method, path: &str) -> bool {
        self.find(method, path).is_some_and(|node| node.endpoint)
    }

    fn find(&self, method: Method, path: &str) -> Option<&Node> {
        let mut node = self.roots.get(&method)?;

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            node = node.children.get(segment)?;
        }

        Some(node)
    }
}

#[cfg(test)]
mod tests;
