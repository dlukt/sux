use std::collections::HashMap;
struct Node {
    children: HashMap<String, Node>,
}

pub struct Router {}

impl Router {
    pub fn new() -> Self {
        Self {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_router() {
        let _router = Router::new();
    }
}
