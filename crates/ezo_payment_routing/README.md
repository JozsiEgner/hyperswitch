# ÉZÓ Payment Routing Core

Deterministic, audit-friendly connector scoring module for Hyperswitch experiments.

## Input metrics

Each eligible connector is evaluated from normalized operational metrics:

- historical success rate (`0.0..=1.0`)
- latency in milliseconds
- processing cost in basis points
- risk score (`0.0..=1.0`)
- current availability

The default weights sum to `1.0` and prioritize payment success while retaining latency, cost, and risk signals.

## Output contract

`decide_gateway` returns:

- `gateway_priority_map`: connector-to-score mapping
- `debit_routing_output`: connectors ordered from highest to lowest score
- `routing_approach`: versioned routing strategy identifier
- `audit`: per-connector score or exclusion reason

## Safety properties

- unavailable connectors are excluded
- invalid or non-finite normalized values are rejected
- invalid weight configurations are rejected
- equal scores use connector name as a deterministic tie-breaker
- no randomness or network access occurs inside the scoring engine

## Verification

From the repository root:

```bash
cargo test -p ezo_payment_routing
cargo clippy -p ezo_payment_routing --all-targets -- -D warnings
```

This crate is an isolated routing core. It does not yet replace Hyperswitch production routing and must be wired into the router behind a feature flag before production use.
