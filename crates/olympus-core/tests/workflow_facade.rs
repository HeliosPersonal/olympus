#[test]
fn workflow_facade_paths_remain_available() {
    use olympus_core::workflow as core;
    use olympus_domain::workflow as domain;

    let graph: domain::graph::WorkflowGraph = core::graph::WorkflowGraph::default_graph();
    let _: &domain::graph::GraphNode = &graph.nodes[0];
    let _: &domain::graph::GraphEdge = &graph.edges[0];
    let _: domain::graph::EdgeKind = core::graph::EdgeKind::Next;
    let _: Result<(), Vec<domain::validate::GraphError>> = core::validate::validate(&graph);
    let _: fn(&domain::graph::WorkflowGraph) -> Result<(), Vec<domain::validate::GraphError>> =
        domain::validate::validate;
    let _: Option<domain::run_input::RolePolicy> = None::<core::run_input::RolePolicy>;
    let _: Option<domain::run_input::RoleBinding> = None::<core::run_input::RoleBinding>;
    let _: Option<domain::run_input::Budget> = None::<core::run_input::Budget>;
    let _: Option<domain::run_input::Route> = None::<core::run_input::Route>;
    let _: domain::run_input::RouteKind = core::run_input::RouteKind::None;
    let _: domain::semantics::SemanticsVersion = core::semantics::CURRENT;
    let _: &[domain::semantics::SemanticsVersion] = core::semantics::SUPPORTED;
    let _: domain::semantics::SemanticsVersion = domain::semantics::CURRENT;
    let _: &[domain::semantics::SemanticsVersion] = domain::semantics::SUPPORTED;
    let _: domain::request_key::RequestKey = core::start_run::RequestKey::try_from("key").unwrap();
}
