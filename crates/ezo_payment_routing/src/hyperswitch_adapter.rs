use std::collections::HashMap;

use crate::{decide_gateway, EzoRoutingWeights, GatewayCandidate, RoutingError};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConnectorRuntimeMetrics {
    pub success_rate: f64,
    pub latency_ms: u32,
    pub cost_bps: u32,
    pub risk_score: f64,
    pub available: bool,
}

impl Default for ConnectorRuntimeMetrics {
    fn default() -> Self {
        Self {
            success_rate: 0.5,
            latency_ms: 1,
            cost_bps: 1,
            risk_score: 0.5,
            available: true,
        }
    }
}

/// Reorders an already eligible Hyperswitch connector list with ÉZÓ scores.
///
/// Safety behavior:
/// - only connectors already present in `connectors` may be returned;
/// - missing runtime metrics use neutral defaults;
/// - if ÉZÓ validation fails, the caller can preserve the original list;
/// - merchant connector account identifiers remain attached to their original values
///   because this function moves complete connector values rather than rebuilding them.
pub fn reorder_hyperswitch_connectors<T, F>(
    connectors: Vec<T>,
    connector_name: F,
    metrics: &HashMap<String, ConnectorRuntimeMetrics>,
    weights: EzoRoutingWeights,
) -> Result<Vec<T>, RoutingError>
where
    F: Fn(&T) -> String,
{
    let candidates = connectors
        .iter()
        .map(|connector| {
            let name = connector_name(connector);
            let runtime = metrics.get(&name).copied().unwrap_or_default();
            GatewayCandidate {
                connector: name,
                success_rate: runtime.success_rate,
                latency_ms: runtime.latency_ms,
                cost_bps: runtime.cost_bps,
                risk_score: runtime.risk_score,
                available: runtime.available,
            }
        })
        .collect::<Vec<_>>();

    let decision = decide_gateway(&candidates, weights)?;
    let priorities = decision
        .debit_routing_output
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index))
        .collect::<HashMap<_, _>>();

    let mut indexed = connectors.into_iter().enumerate().collect::<Vec<_>>();
    indexed.sort_by_key(|(original_index, connector)| {
        let name = connector_name(connector);
        priorities
            .get(name.as_str())
            .copied()
            .unwrap_or(decision.debit_routing_output.len() + *original_index)
    });

    Ok(indexed.into_iter().map(|(_, connector)| connector).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct Connector {
        name: &'static str,
        merchant_connector_id: &'static str,
    }

    #[test]
    fn reorders_complete_connector_values_without_losing_mca_identity() {
        let connectors = vec![
            Connector {
                name: "slow_gateway",
                merchant_connector_id: "mca_slow",
            },
            Connector {
                name: "fast_gateway",
                merchant_connector_id: "mca_fast",
            },
        ];
        let metrics = HashMap::from([
            (
                "slow_gateway".to_string(),
                ConnectorRuntimeMetrics {
                    success_rate: 0.90,
                    latency_ms: 500,
                    cost_bps: 40,
                    risk_score: 0.15,
                    available: true,
                },
            ),
            (
                "fast_gateway".to_string(),
                ConnectorRuntimeMetrics {
                    success_rate: 0.98,
                    latency_ms: 100,
                    cost_bps: 20,
                    risk_score: 0.05,
                    available: true,
                },
            ),
        ]);

        let result = reorder_hyperswitch_connectors(
            connectors,
            |connector| connector.name.to_string(),
            &metrics,
            EzoRoutingWeights::default(),
        )
        .unwrap();

        assert_eq!(result[0].name, "fast_gateway");
        assert_eq!(result[0].merchant_connector_id, "mca_fast");
    }

    #[test]
    fn neutral_defaults_keep_input_order_deterministic() {
        let connectors = vec!["gateway_b", "gateway_a"];
        let result = reorder_hyperswitch_connectors(
            connectors.clone(),
            |connector| (*connector).to_string(),
            &HashMap::new(),
            EzoRoutingWeights::default(),
        )
        .unwrap();

        assert_eq!(result, vec!["gateway_a", "gateway_b"]);
    }
}
