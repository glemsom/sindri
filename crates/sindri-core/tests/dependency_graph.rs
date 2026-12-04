mod support;

use support::{resolved_graph, workspace_metadata};

#[test]
fn core_reaches_no_terminal_and_no_argument_parser() {
    let metadata = workspace_metadata();
    let graph = resolved_graph(metadata);

    let offending = graph.paths_to_banned("sindri-core");

    assert!(
        offending.is_empty(),
        "sindri-core must reach neither a terminal nor an argument parser:\n  {}",
        offending.join("\n  ")
    );
}
