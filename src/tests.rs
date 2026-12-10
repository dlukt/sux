use super::*;

#[test]
fn new_router() {
    let _router = Router::new();
}

#[test]
fn insert_static_route() {
    let mut router = Router::new();

    router.insert("/users/profile");

    assert!(!router.root.children["users"].endpoint);

    assert!(
        router.root.children["users"]
            .children["profile"]
            .endpoint
    );
}

#[test]
fn match_static_routes() {
    let mut router = Router::new();

    router.insert("/");
    router.insert("/users/profile");
    router.insert("/users/settings");

    assert!(router.contains("/"));
    assert!(router.contains("/users/profile"));
    assert!(router.contains("/users/settings"));

    assert!(!router.contains("/users"));
    assert!(!router.contains("/users/unknown"));
    assert!(!router.contains("/products"));
}