// The graphs the core publishes: the default one and the agent delivery one.
export const DEFAULT_GRAPH = {
  "schema_version": 1,
  "nodes": [
    {
      "key": "context",
      "kind": "agent",
      "title": "context",
      "role": "explorer",
      "config": {}
    },
    {
      "key": "analysis",
      "kind": "agent",
      "title": "analysis",
      "role": "analyst",
      "config": {}
    },
    {
      "key": "developer",
      "kind": "agent",
      "title": "developer",
      "role": "developer",
      "config": {}
    },
    {
      "key": "qa",
      "kind": "agent",
      "title": "qa",
      "role": "qa",
      "config": {}
    },
    {
      "key": "join_dev_qa",
      "kind": "join",
      "title": "join_dev_qa",
      "role": null,
      "config": {}
    },
    {
      "key": "oracle_review",
      "kind": "agent",
      "title": "oracle_review",
      "role": "oracle",
      "config": {}
    },
    {
      "key": "oracle_gate",
      "kind": "gate",
      "title": "oracle_gate",
      "role": null,
      "config": {}
    },
    {
      "key": "ci",
      "kind": "operation",
      "title": "ci",
      "role": null,
      "config": {
        "operation": "ci"
      }
    },
    {
      "key": "approval",
      "kind": "human",
      "title": "approval",
      "role": null,
      "config": {
        "approval_scope": "production"
      }
    },
    {
      "key": "deploy",
      "kind": "operation",
      "title": "deploy",
      "role": null,
      "config": {
        "operation": "deploy"
      }
    }
  ],
  "edges": [
    {
      "from": "context",
      "to": "analysis",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "analysis",
      "to": "developer",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "analysis",
      "to": "qa",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "developer",
      "to": "join_dev_qa",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "qa",
      "to": "join_dev_qa",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "join_dev_qa",
      "to": "oracle_review",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "oracle_review",
      "to": "oracle_gate",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "oracle_gate",
      "to": "ci",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "ci",
      "to": "approval",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "approval",
      "to": "deploy",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "oracle_gate",
      "to": "developer",
      "kind": "rework",
      "max_iterations": 3
    }
  ]
};
export const DELIVERY_GRAPH = {
  "schema_version": 1,
  "nodes": [
    {
      "key": "context",
      "kind": "agent",
      "title": "context",
      "role": "explorer",
      "config": {}
    },
    {
      "key": "analysis",
      "kind": "agent",
      "title": "analysis",
      "role": "analyst",
      "config": {}
    },
    {
      "key": "developer",
      "kind": "agent",
      "title": "developer",
      "role": "developer",
      "config": {}
    },
    {
      "key": "qa",
      "kind": "agent",
      "title": "qa",
      "role": "qa",
      "config": {}
    },
    {
      "key": "join_dev_qa",
      "kind": "join",
      "title": "join_dev_qa",
      "role": null,
      "config": {}
    },
    {
      "key": "paired_verify",
      "kind": "operation",
      "title": "paired_verify",
      "role": null,
      "config": {
        "operation": "paired_verification"
      }
    },
    {
      "key": "oracle_review",
      "kind": "agent",
      "title": "oracle_review",
      "role": "oracle",
      "config": {}
    },
    {
      "key": "gate_implementation",
      "kind": "gate",
      "title": "gate_implementation",
      "role": null,
      "config": {}
    },
    {
      "key": "gate_tests",
      "kind": "gate",
      "title": "gate_tests",
      "role": null,
      "config": {}
    },
    {
      "key": "ci",
      "kind": "operation",
      "title": "ci",
      "role": null,
      "config": {
        "operation": "ci"
      }
    },
    {
      "key": "ci_gate",
      "kind": "gate",
      "title": "ci_gate",
      "role": null,
      "config": {}
    },
    {
      "key": "merge",
      "kind": "operation",
      "title": "merge",
      "role": null,
      "config": {
        "operation": "merge"
      }
    },
    {
      "key": "candidate",
      "kind": "operation",
      "title": "candidate",
      "role": null,
      "config": {
        "operation": "candidate_build"
      }
    },
    {
      "key": "approval",
      "kind": "human",
      "title": "approval",
      "role": null,
      "config": {
        "approval_scope": "production"
      }
    },
    {
      "key": "deploy",
      "kind": "operation",
      "title": "deploy",
      "role": null,
      "config": {
        "operation": "deploy"
      }
    }
  ],
  "edges": [
    {
      "from": "context",
      "to": "analysis",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "analysis",
      "to": "developer",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "analysis",
      "to": "qa",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "developer",
      "to": "join_dev_qa",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "qa",
      "to": "join_dev_qa",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "join_dev_qa",
      "to": "paired_verify",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "paired_verify",
      "to": "oracle_review",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "oracle_review",
      "to": "gate_implementation",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "gate_implementation",
      "to": "gate_tests",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "gate_tests",
      "to": "ci",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "ci",
      "to": "ci_gate",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "ci_gate",
      "to": "merge",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "merge",
      "to": "candidate",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "candidate",
      "to": "approval",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "approval",
      "to": "deploy",
      "kind": "next",
      "max_iterations": null
    },
    {
      "from": "gate_implementation",
      "to": "developer",
      "kind": "rework",
      "max_iterations": 3
    },
    {
      "from": "gate_tests",
      "to": "qa",
      "kind": "rework",
      "max_iterations": 3
    },
    {
      "from": "ci_gate",
      "to": "developer",
      "kind": "rework",
      "max_iterations": 3
    }
  ]
};
