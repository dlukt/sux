use super::*;

fn dummy() -> String {
    String::new()
}

#[test]
fn new_router() {
    let router = Router::new();

    assert!(router.roots.is_empty());
}

#[test]
fn insert_static_route() {
    let mut router = Router::new();

    router.insert(Method::Get, "/users/profile", dummy);

    let root = &router.roots[&Method::Get];

    assert!(root.children["users"].handler.is_none());

    assert!(root.children["users"].children["profile"].handler.is_some());
}

#[test]
fn match_static_routes() {
    let mut router = Router::new();

    router.insert(Method::Get, "/", dummy);
    router.insert(Method::Get, "/users/profile", dummy);
    router.insert(Method::Get, "/users/settings", dummy);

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

    router.insert(Method::Get, "/users", dummy);
    router.insert(Method::Post, "/users", dummy);
    router.insert(Method::Delete, "/users/123", dummy);

    assert!(router.contains(Method::Get, "/users"));
    assert!(router.contains(Method::Post, "/users"));
    assert!(router.contains(Method::Delete, "/users/123"));

    assert!(!router.contains(Method::Put, "/users"));
    assert!(!router.contains(Method::Delete, "/users"));
    assert!(!router.contains(Method::Get, "/users/123"));
}

#[test]
fn dispatch_handler() {
    let mut router = Router::new();

    router.insert(Method::Get, "/users", || "List users".to_string());

    router.insert(Method::Post, "/users", || "Create user".to_string());

    assert_eq!(
        router.dispatch(Method::Get, "/users"),
        Some("List users".to_string())
    );

    assert_eq!(
        router.dispatch(Method::Post, "/users"),
        Some("Create user".to_string())
    );

    assert_eq!(router.dispatch(Method::Delete, "/users"), None);
}

#[test]
fn handler_with_captured_variable() {
    let mut router = Router::new();

    let message = String::from("Hello Users");

    router.insert(Method::Get, "/users", move || message.clone());

    assert_eq!(
        router.dispatch(Method::Get, "/users"),
        Some("Hello Users".to_string())
    );
}
