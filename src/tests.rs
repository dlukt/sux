use super::*;

#[test]
fn new_router() {
    let router = Router::new();

    assert!(router.roots.is_empty());
}

#[test]
fn insert_static_route() {
    let mut router = Router::new();

    router.insert(Method::Get, "/users/profile");

    let root = &router.roots[&Method::Get];

    assert!(!root.children["users"].endpoint);

    assert!(
        root.children["users"]
            .children["profile"]
            .endpoint
    );
}

#[test]
fn match_static_routes() {
    let mut router = Router::new();

    router.insert(Method::Get, "/");
    router.insert(Method::Get, "/users/profile");
    router.insert(Method::Get, "/users/settings");

    assert!(router.contains(Method::Get, "/"));
    assert!(router.contains(Method::Get, "/users/profile"));
    assert!(router.contains(Method::Get, "/users/settings"));

    assert!(!router.contains(Method::Get, "/users"));
    assert!(!router.contains(Method::Get, "/users/unknown"));
    assert!(!router.contains(Method::Get, "/products"));
}

#[test]
fn separate_method_trees() {
    let mut router = Router::new();

    router.insert(Method::Get, "/users");
    router.insert(Method::Post, "/users");
    router.insert(Method::Delete, "/users/123");

    assert!(router.contains(Method::Get, "/users"));
    assert!(router.contains(Method::Post, "/users"));
    assert!(router.contains(Method::Delete, "/users/123"));

    assert!(!router.contains(Method::Put, "/users"));
    assert!(!router.contains(Method::Delete, "/users"));
    assert!(!router.contains(Method::Get, "/users/123"));
}