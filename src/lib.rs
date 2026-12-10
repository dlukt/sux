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

pub struct Params<'a> {
    names: &'a [String],
    values: Vec<&'a str>,
}

impl<'a> Params<'a> {
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.names
            .iter()
            .zip(&self.values)
            .find_map(|(key, value)| (key == name).then_some(*value))
    }
}

pub type Handler = dyn Fn(&Params<'_>) -> String + Send + Sync + 'static;

#[derive(Default)]
struct Node {
    children: HashMap<String, Node>,
    parameter: Option<Box<Node>>,
    wildcard: Option<Box<Node>>,
    parameter_names: Vec<String>,
    handler: Option<Box<Handler>>,
}

impl Node {
    fn find<'path>(&self, path: &'path str, values: &mut Vec<&'path str>) -> Option<&Self> {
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

            values.pop();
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
    ) {
        let mut node = self.roots.entry(method).or_default();
        let mut names = Vec::new();

        for segment in path.split('/').filter(|s| !s.is_empty()) {
            if let Some(name) = segment.strip_prefix(':') {
                names.push(name.to_string());

                node = node
                    .parameter
                    .get_or_insert_with(|| Box::new(Node::default()))
                    .as_mut();
            } else if let Some(name) = segment.strip_prefix('*') {
                names.push(name.to_string());

                node = node
                    .wildcard
                    .get_or_insert_with(|| Box::new(Node::default()))
                    .as_mut();
            } else {
                node = node.children.entry(segment.to_string()).or_default();
            }
        }

        node.parameter_names = names;
        node.handler = Some(Box::new(handler));
    }

    pub fn contains(&self, method: Method, path: &str) -> bool {
        self.find(method, path).is_some()
    }

    fn find<'path>(&self, method: Method, path: &'path str) -> Option<(&Node, Vec<&'path str>)> {
        let mut values = Vec::new();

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
}

#[cfg(test)]
mod tests;
