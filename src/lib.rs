use std::collections::HashMap;
#[derive(Default)]
struct Node {
    children: HashMap<String, Node>,
    endpoint: bool,
}

pub struct Router {
    root: Node,
}

impl Router {
    pub fn new() -> Self {
        Self {
            root: Node::default(),
        }
    }

    pub fn insert(&mut self, path: &str) {
        let mut node = &mut self.root;

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            node = node.children.entry(segment.to_string()).or_default();
        }

        node.endpoint = true;
    }

    pub fn contains(&self, path: &str) -> bool {
        self.find(path).is_some_and(|node| node.endpoint)
    }

    fn find(&self, path: &str) -> Option<&Node> {
        let mut node = &self.root;

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            node = node.children.get(segment)?;
        }

        Some(node)
    }
}

#[cfg(test)]
mod tests;
