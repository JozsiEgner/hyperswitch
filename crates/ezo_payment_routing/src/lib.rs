#![forbid(unsafe_code)]

pub mod hyperswitch_adapter;

use std::{cmp::Ordering, collections::BTreeMap};

pub const ROUTING_APPROACH: &str = "ezo_deterministic_v1";

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayCandidate {
    pub connector: String,
    pub success_rate: f64,
    pub latency_ms: u32,
    pub cost_bps: u32,
    pub risk_score: f64,
    pub available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EzoRoutingWeights {
    pub success_rate: f64,
    pub latency: f64,
    pub cost: f64,
    pub risk: f64,
}

impl Default for EzoRoutingWeights {
    fn default() -> Self {
        Self {
            success_rate: 0.55,
            latency: 0.15,
            cost: 0.15,
            risk: 0.15,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EzoRoutingDecision {
    pub gateway_priority_map: BTreeMap<String, f64>,
    pub debit_routing_output: Vec<String>,
    pub routing_approach: &'static str,
    pub audit: Vec<GatewayAudit>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayAudit {
    pub connector: String,
    pub score: f64,
    pub excluded: bool,
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RoutingError {
    EmptyCandidateSet,
    InvalidWeights,
    InvalidCandidate { connector: String, field: &'static str },
    NoAvailableConnector,
}

pub fn decide_gateway(
    candidates: &[GatewayCandidate],
    weights: EzoRoutingWeights,
) -> Result<EzoRoutingDecision, RoutingError> {
    if candidates.is_empty() {
        return Err(RoutingError::EmptyCandidateSet);
    }
    validate_weights(weights)?;

    let max_latency = candidates
        .iter()
        .map(|candidate| candidate.latency_ms)
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let max_cost = candidates
        .iter()
        .map(|candidate| candidate.cost_bps)
        .max()
        .unwrap_or(1)
        .max(1) as f64;

    let mut scored = Vec::with_capacity(candidates.len());
    let mut audit = Vec::with_capacity(candidates.len());

    for candidate in candidates {
        validate_candidate(candidate)?;

        if !candidate.available {
            audit.push(GatewayAudit {
                connector: candidate.connector.clone(),
                score: 0.0,
                excluded: true,
                reason: Some("connector_unavailable"),
            });
            continue;
        }

        let latency_quality = 1.0 - (f64::from(candidate.latency_ms) / max_latency);
        let cost_quality = 1.0 - (f64::from(candidate.cost_bps) / max_cost);
        let risk_quality = 1.0 - candidate.risk_score;

        let score = clamp01(
            candidate.success_rate * weights.success_rate
                + latency_quality * weights.latency
                + cost_quality * weights.cost
                + risk_quality * weights.risk,
        );

        audit.push(GatewayAudit {
            connector: candidate.connector.clone(),
            score,
            excluded: false,
            reason: None,
        });
        scored.push((candidate.connector.clone(), score));
    }

    if scored.is_empty() {
        return Err(RoutingError::NoAvailableConnector);
    }

    scored.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(Ordering::Equal)
            .then_with(|| left.0.cmp(&right.0))
    });

    let gateway_priority_map = scored.iter().cloned().collect();
    let debit_routing_output = scored.into_iter().map(|(connector, _)| connector).collect();

    Ok(EzoRoutingDecision {
        gateway_priority_map,
        debit_routing_output,
        routing_approach: ROUTING_APPROACH,
        audit,
    })
}

fn validate_weights(weights: EzoRoutingWeights) -> Result<(), RoutingError> {
    let values = [weights.success_rate, weights.latency, weights.cost, weights.risk];
    let valid = values.iter().all(|value| value.is_finite() && *value >= 0.0);
    let sum: f64 = values.into_iter().sum();

    if !valid || (sum - 1.0).abs() > 1e-9 {
        return Err(RoutingError::InvalidWeights);
    }
    Ok(())
}

fn validate_candidate(candidate: &GatewayCandidate) -> Result<(), RoutingError> {
    if candidate.connector.trim().is_empty() {
        return Err(RoutingError::InvalidCandidate {
            connector: candidate.connector.clone(),
            field: "connector",
        });
    }
    if !is_unit_interval(candidate.success_rate) {
        return Err(RoutingError::InvalidCandidate {
            connector: candidate.connector.clone(),
            field: "success_rate",
        });
    }
    if !is_unit_interval(candidate.risk_score) {
        return Err(RoutingError::InvalidCandidate {
            connector: candidate.connector.clone(),
            field: "risk_score",
        });
    }
    Ok(())
}

fn is_unit_interval(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        connector: &str,
        success_rate: f64,
        latency_ms: u32,
        cost_bps: u32,
        risk_score: f64,
    ) -> GatewayCandidate {
        GatewayCandidate {
            connector: connector.to_owned(),
            success_rate,
            latency_ms,
            cost_bps,
            risk_score,
            available: true,
        }
    }

    #[test]
    fn produces_deterministic_priority_order() {
        let candidates = vec![
            candidate("gateway_a", 0.98, 350, 55, 0.08),
            candidate("gateway_b", 0.95, 120, 30, 0.04),
        ];

        let first = decide_gateway(&candidates, EzoRoutingWeights::default()).unwrap();
        let second = decide_gateway(&candidates, EzoRoutingWeights::default()).unwrap();

        assert_eq!(first, second);
        assert_eq!(first.debit_routing_output[0], "gateway_b");
        assert_eq!(first.routing_approach, ROUTING_APPROACH);
    }

    #[test]
    fn excludes_unavailable_connectors() {
        let mut unavailable = candidate("gateway_a", 1.0, 1, 1, 0.0);
        unavailable.available = false;
        let available = candidate("gateway_b", 0.90, 100, 20, 0.1);

        let result = decide_gateway(&[unavailable, available], EzoRoutingWeights::default()).unwrap();

        assert_eq!(result.debit_routing_output, vec!["gateway_b"]);
        assert!(result.audit.iter().any(|item| item.excluded));
    }

    #[test]
    fn rejects_invalid_weights_and_metrics() {
        let invalid_weights = EzoRoutingWeights {
            success_rate: 0.8,
            latency: 0.8,
            cost: 0.0,
            risk: 0.0,
        };
        assert_eq!(
            decide_gateway(&[candidate("gateway", 0.9, 10, 10, 0.1)], invalid_weights),
            Err(RoutingError::InvalidWeights)
        );

        let invalid = candidate("gateway", 1.2, 10, 10, 0.1);
        assert!(matches!(
            decide_gateway(&[invalid], EzoRoutingWeights::default()),
            Err(RoutingError::InvalidCandidate { field: "success_rate", .. })
        ));
    }
}
