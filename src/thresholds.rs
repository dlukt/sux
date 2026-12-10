use std::{hint::black_box, mem::size_of};

use super::*;

#[path = "../benches/support/mod.rs"]
mod support;

#[test]
#[ignore = "release-mode benchmark"]
fn measure_thresholds() {
    measure_children();
    measure_parameters();
}

fn measure_children() {
    println!("Static children (ns/lookup, 75% hits)");
    println!("  count      common prefix       varied names");
    println!("              Vec  HashMap      Vec  HashMap");
    for count in [1, 2, 4, 6, 8, 10, 12, 16, 20, 24, 32, 48, 64] {
        let common = measure_fanout(count, |i| format!("resource-{i:04}"));
        let varied = measure_fanout(count, |i| {
            format!(
                "{}-{i}",
                ["items", "settings", "profile", "users", "history"][i % 5]
            )
        });
        println!(
            "{count:7}    {:5.1}  {:7.1}    {:5.1}  {:7.1}",
            common.0, common.1, varied.0, varied.1,
        );
    }
}

fn measure_fanout(count: usize, key: impl Fn(usize) -> String) -> (f64, f64) {
    let keys: Vec<_> = (0..count).map(&key).collect();
    let queries: Vec<_> = (0..256)
        .map(|i| {
            // Uniform hits in shuffled order and same-shape misses.
            if i % 4 == 0 {
                key(100 + i)
            } else {
                keys[(i * 13 + i / 3) % count].clone()
            }
        })
        .collect();
    let nodes = || keys.iter().cloned().map(|key| (key, Node::default()));
    let scan = Children::Small(nodes().collect());
    let map = Children::Large(nodes().collect());

    let measure = |children: &Children| {
        for query in &queries {
            assert_eq!(children.get(query).is_some(), keys.contains(query));
        }
        support::median_ns(queries.len(), || {
            for query in &queries {
                black_box(black_box(children).get(black_box(query)));
            }
        })
    };
    (measure(&scan), measure(&map))
}

fn measure_parameters() {
    let mut router = Router::new();
    let paths = (0..=16)
        .map(|count| {
            let mut route = String::from("/params");
            let mut path = String::from("/params");
            for i in 0..count {
                route.push_str(&format!("/:p{i}"));
                path.push_str("/abc");
            }
            router
                .insert(Method::Get, &route, |_| String::new())
                .unwrap();
            path
        })
        .collect::<Vec<_>>();

    let root = &router.roots[&Method::Get];
    println!("Inline captures (ns/lookup, including traversal and reading the last capture)");
    println!(
        "  slots   bytes     static        1        3        4        8        9       16    mixed"
    );
    measure_inline::<0>(root, &paths);
    measure_inline::<2>(root, &paths);
    measure_inline::<4>(root, &paths);
    measure_inline::<6>(root, &paths);
    measure_inline::<8>(root, &paths);
    measure_inline::<12>(root, &paths);
    measure_inline::<16>(root, &paths);
}

fn measure_inline<const N: usize>(root: &Node, paths: &[String]) {
    let lookup = |path: &str| {
        let mut values = ParamValues::<N>::new();
        let node = black_box(root).find(black_box(path), &mut values).unwrap();
        black_box(node);
        black_box(values.iter().last());
    };
    print!("{N:7} {:7}   ", size_of::<ParamValues<'_, N>>());
    for count in [0, 1, 3, 4, 8, 9, 16] {
        let ns = support::median_ns(1, || lookup(&paths[count]));
        print!("{ns:9.1}");
    }
    let mix = [0, 1, 2, 3, 1, 0, 3, 4, 1, 2, 5, 0, 8, 3, 0, 1, 2, 3, 0, 9];
    let ns = support::median_ns(mix.len(), || {
        for count in mix {
            lookup(&paths[count]);
        }
    });
    println!("{ns:9.1}");
}
