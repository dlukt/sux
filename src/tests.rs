use super::*;

fn dummy(_: &Params<'_>) -> String {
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

    router.insert(Method::Get, "/users/profile", dummy).unwrap();

    let root = &router.roots[&Method::Get];

    let users = root.children.get("users").unwrap();
    let profile = users.children.get("profile").unwrap();

    assert!(users.handler.is_none());
    assert!(profile.handler.is_some());
}

#[test]
fn match_static_routes() {
    let mut router = Router::new();

    router.insert(Method::Get, "/", dummy).unwrap();
    router.insert(Method::Get, "/users/profile", dummy).unwrap();
    router
        .insert(Method::Get, "/users/settings", dummy)
        .unwrap();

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

    router.insert(Method::Get, "/users", dummy).unwrap();
    router.insert(Method::Post, "/users", dummy).unwrap();
    router.insert(Method::Delete, "/users/123", dummy).unwrap();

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

    router
        .insert(Method::Get, "/users", |_| "List users".to_string())
        .unwrap();

    router
        .insert(Method::Post, "/users", |_| "Create user".to_string())
        .unwrap();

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

    router
        .insert(Method::Get, "/users", move |_| message.clone())
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/users"),
        Some("Hello Users".to_string())
    );
}

#[test]
fn match_parameter_routes() {
    let mut router = Router::new();

    router.insert(Method::Get, "/users/:id", dummy).unwrap();
    router
        .insert(Method::Get, "/users/:id/profile", dummy)
        .unwrap();

    assert!(router.contains(Method::Get, "/users/123"));
    assert!(router.contains(Method::Get, "/users/abc"));
    assert!(router.contains(Method::Get, "/users/123/profile"));

    assert!(!router.contains(Method::Get, "/users"));
    assert!(!router.contains(Method::Get, "/users/123/unknown"));
}

#[test]
fn static_route_priority() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/users/:id", |_| "dynamic".to_string())
        .unwrap();

    router
        .insert(Method::Get, "/users/settings", |_| "static".to_string())
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/users/settings"),
        Some("static".to_string())
    );
}

#[test]
fn parameter_backtracking() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/users/settings/edit", dummy)
        .unwrap();

    router
        .insert(Method::Get, "/users/:id/profile", |_| "profile".to_string())
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/users/settings/profile"),
        Some("profile".to_string())
    );
}

#[test]
fn extract_parameters() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/users/:id/products/:pid", |params| {
            format!(
                "{}:{}",
                params.get("id").unwrap(),
                params.get("pid").unwrap()
            )
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/users/123/products/456"),
        Some("123:456".to_string())
    );
}

#[test]
fn parameter_names_per_route() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/users/:id/profile", |params| {
            params.get("id").unwrap().to_string()
        })
        .unwrap();

    router
        .insert(Method::Get, "/users/:name/settings", |params| {
            params.get("name").unwrap().to_string()
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/users/123/profile"),
        Some("123".to_string())
    );

    assert_eq!(
        router.dispatch(Method::Get, "/users/alice/settings"),
        Some("alice".to_string())
    );
}

#[test]
fn parameter_backtracking_cleanup() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/users/settings/:section/edit", dummy)
        .unwrap();

    router
        .insert(Method::Get, "/users/:id/profile/view", |params| {
            params.get("id").unwrap().to_string()
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/users/settings/profile/view"),
        Some("settings".to_string())
    );
}

#[test]
fn match_wildcard() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/files/*path", |params| {
            params.get("path").unwrap().to_string()
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/files/images/logo.png"),
        Some("images/logo.png".to_string())
    );

    assert!(!router.contains(Method::Get, "/files"));
    assert!(!router.contains(Method::Get, "/files/"));
}

#[test]
fn wildcard_preserves_slashes() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/files/*path", |params| {
            params.get("path").unwrap().to_string()
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/files/a//b/"),
        Some("a//b/".to_string())
    );
}

#[test]
fn wildcard_priority() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/files/*path", |_| "wildcard".to_string())
        .unwrap();

    router
        .insert(Method::Get, "/files/:id", |_| "parameter".to_string())
        .unwrap();

    router
        .insert(Method::Get, "/files/logo.png", |_| "static".to_string())
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/files/logo.png"),
        Some("static".to_string())
    );

    assert_eq!(
        router.dispatch(Method::Get, "/files/123"),
        Some("parameter".to_string())
    );

    assert_eq!(
        router.dispatch(Method::Get, "/files/images/logo.png"),
        Some("wildcard".to_string())
    );
}

#[test]
fn wildcard_backtracking() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/files/:id/edit", dummy)
        .unwrap();

    router
        .insert(Method::Get, "/files/*path", |params| {
            params.get("path").unwrap().to_string()
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/files/123/view"),
        Some("123/view".to_string())
    );
}

#[test]
fn parameter_and_wildcard() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/users/:id/files/*path", |params| {
            format!(
                "{}:{}",
                params.get("id").unwrap(),
                params.get("path").unwrap()
            )
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/users/123/files/images/logo.png"),
        Some("123:images/logo.png".to_string())
    );
}

// Route validation

#[test]
fn reject_invalid_path() {
    let mut router = Router::new();

    assert_eq!(
        router.insert(Method::Get, "users", dummy),
        Err(RouteError::InvalidPath)
    );
}

#[test]
fn reject_empty_parameter_name() {
    let mut router = Router::new();

    assert_eq!(
        router.insert(Method::Get, "/users/:", dummy),
        Err(RouteError::EmptyParameterName)
    );

    assert_eq!(
        router.insert(Method::Get, "/files/*", dummy),
        Err(RouteError::EmptyParameterName)
    );
}

#[test]
fn reject_duplicate_parameter_name() {
    let mut router = Router::new();

    assert_eq!(
        router.insert(Method::Get, "/users/:id/:id", dummy),
        Err(RouteError::DuplicateParameterName("id".to_string()))
    );

    assert_eq!(
        router.insert(Method::Get, "/users/:id/*id", dummy),
        Err(RouteError::DuplicateParameterName("id".to_string()))
    );
}

#[test]
fn reject_non_terminal_wildcard() {
    let mut router = Router::new();

    assert_eq!(
        router.insert(Method::Get, "/files/*path/edit", dummy),
        Err(RouteError::WildcardNotLast)
    );
}

#[test]
fn reject_duplicate_route() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/users/:id/profile", |params| {
            params.get("id").unwrap().to_string()
        })
        .unwrap();

    assert_eq!(
        router.insert(Method::Get, "/users/:id/profile", dummy),
        Err(RouteError::DuplicateRoute)
    );

    assert_eq!(
        router.insert(Method::Get, "/users/:name/profile", dummy),
        Err(RouteError::DuplicateRoute)
    );

    assert_eq!(
        router.dispatch(Method::Get, "/users/123/profile"),
        Some("123".to_string())
    );

    assert!(
        router
            .insert(Method::Post, "/users/:name/profile", dummy)
            .is_ok()
    );
}

#[test]
fn invalid_route_does_not_modify_tree() {
    let mut router = Router::new();

    assert!(
        router
            .insert(Method::Get, "/files/*path/edit", dummy)
            .is_err()
    );

    assert!(router.roots.is_empty());
}

#[test]
fn parameter_storage() {
    let mut values = ParamValues::<2>::new();

    values.push("one");
    values.push("two");

    assert_eq!(values.inline_len, 2);
    assert_eq!(values.overflow.capacity(), 0);

    values.push("three");

    assert!(values.iter().eq(["one", "two", "three"]));

    assert_eq!(values.pop(), Some("three"));
    assert_eq!(values.pop(), Some("two"));

    values.push("four");

    assert!(values.iter().eq(["one", "four"]));

    assert_eq!(values.pop(), Some("four"));
    assert_eq!(values.pop(), Some("one"));
    assert_eq!(values.pop(), None);
}

#[test]
fn parameter_overflow() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/:a/:b/:c/:d/:e/:f/:g/:h/:i/:j", |params| {
            format!(
                "{}:{}:{}",
                params.get("a").unwrap(),
                params.get("i").unwrap(),
                params.get("j").unwrap()
            )
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/1/2/3/4/5/6/7/8/9/10"),
        Some("1:9:10".to_string())
    );
}

#[test]
fn parameter_overflow_backtracking() {
    let mut router = Router::new();

    router
        .insert(Method::Get, "/:a/:b/:c/:d/:e/:f/:g/:h/:i/edit", dummy)
        .unwrap();

    router
        .insert(Method::Get, "/*path", |params| {
            params.get("path").unwrap().to_string()
        })
        .unwrap();

    assert_eq!(
        router.dispatch(Method::Get, "/1/2/3/4/5/6/7/8/9/view"),
        Some("1/2/3/4/5/6/7/8/9/view".to_string())
    );
}

#[test]
fn small_children_storage() {
    let mut router = Router::new();

    for i in 0..CHILDREN_THRESHOLD {
        router
            .insert(Method::Get, &format!("/route{i}"), dummy)
            .unwrap();
    }

    let root = &router.roots[&Method::Get];

    assert!(matches!(&root.children, Children::Small(_)));

    for i in 0..CHILDREN_THRESHOLD {
        assert!(router.contains(Method::Get, &format!("/route{i}")));
    }
}

#[test]
fn children_promote_to_hashmap() {
    let mut router = Router::new();

    for i in 0..=CHILDREN_THRESHOLD {
        router
            .insert(Method::Get, &format!("/route{i}"), dummy)
            .unwrap();
    }

    let root = &router.roots[&Method::Get];

    assert!(matches!(&root.children, Children::Large(_)));

    for i in 0..=CHILDREN_THRESHOLD {
        assert!(router.contains(Method::Get, &format!("/route{i}")));
    }

    assert!(!router.contains(Method::Get, "/unknown"));
}

#[test]
fn existing_child_does_not_promote() {
    let mut router = Router::new();

    for i in 0..CHILDREN_THRESHOLD {
        router
            .insert(Method::Get, &format!("/route{i}"), dummy)
            .unwrap();
    }

    router
        .insert(Method::Get, "/route0/profile", dummy)
        .unwrap();

    let root = &router.roots[&Method::Get];

    assert!(matches!(&root.children, Children::Small(_)));

    assert!(router.contains(Method::Get, "/route0/profile"));
}
