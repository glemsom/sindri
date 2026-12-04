mod support;

use std::path::Path;

use support::{resolved_graph, sources, workspace_metadata};

const JOINED_IN_CORE: [&str; 5] = [
    "Asking::new",
    "Shell::new",
    "Run::new",
    "Record::open",
    "Client::for_endpoint",
];

#[test]
fn front_end_depends_on_the_core() {
    let metadata = workspace_metadata();
    let graph = resolved_graph(metadata);

    let dependencies = graph.direct_dependencies("sindri");

    assert!(
        dependencies.contains(&"sindri-core"),
        "crates/sindri must depend on sindri-core, its dependencies are {dependencies:?}"
    );
}

#[test]
fn core_depends_on_no_front_end() {
    let metadata = workspace_metadata();
    let graph = resolved_graph(metadata);

    let dependencies = graph.direct_dependencies("sindri-core");

    assert!(
        !dependencies.contains(&"sindri"),
        "sindri-core must not depend on a front end, its dependencies are {dependencies:?}"
    );
}

#[test]
fn no_front_end_module_assembles_a_run() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut named = Vec::new();
    for path in sources(&root) {
        let source = std::fs::read_to_string(&path).expect("a source file is readable");
        for (number, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            for part in JOINED_IN_CORE {
                if code.contains(part) {
                    named.push(format!("{}:{}: {part}", path.display(), number + 1));
                }
            }
        }
    }

    assert!(
        named.is_empty(),
        "the core is the only place a run is joined, and these name a part of one: {named:#?}"
    );
}
