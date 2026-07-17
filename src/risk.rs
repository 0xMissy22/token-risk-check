/// Pure-logic core for the token-risk-check plugin.
/// No WASM dependency. Fully testable with `cargo test`.
use std::collections::HashMap;

/// Risk level for a token.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum RiskLevel {
    Green,
    Amber,
    Red,
}

impl std::fmt::Display for RiskLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RiskLevel::Green => write!(f, "GREEN"),
            RiskLevel::Amber => write!(f, "AMBER"),
            RiskLevel::Red => write!(f, "RED"),
        }
    }
}

/// Risk assessment result.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RiskReport {
    pub mint: String,
    pub symbol: String,
    pub name: String,
    pub risk_level: RiskLevel,
    pub reasons: Vec<String>,
    pub details: HashMap<String, String>,
}

impl RiskReport {
    pub fn to_summary(&self) -> String {
        let mut out = format!(
            "[{}] {} ({}) — {}",
            self.risk_level, self.name, self.symbol, self.mint
        );
        if !self.reasons.is_empty() {
            out.push_str("\nReasons:");
            for r in &self.reasons {
                out.push_str(&format!("\n  - {r}"));
            }
        }
        if !self.details.is_empty() {
            out.push_str("\nDetails:");
            for (k, v) in &self.details {
                out.push_str(&format!("\n  {k}: {v}"));
            }
        }
        out
    }
}

/// Configuration resolved from the plugin's own __config section.
pub struct RiskCheckConfig {
    pub rpc_url: String,
    pub max_holder_pct: f64,
}

impl RiskCheckConfig {
    pub fn from_section(section: &HashMap<String, String>) -> Self {
        let rpc_url = section
            .get("rpc_url")
            .filter(|v| !v.is_empty())
            .cloned()
            .unwrap_or_else(|| "https://api.mainnet-beta.solana.com".to_string());
        let max_holder_pct = section
            .get("max_holder_pct")
            .and_then(|v| v.parse().ok())
            .unwrap_or(30.0);
        Self {
            rpc_url,
            max_holder_pct,
        }
    }
}

/// On-chain mint data extracted from RPC responses.
#[derive(Debug, Clone, Default)]
pub struct MintData {
    pub mint_authority: Option<String>,
    pub freeze_authority: Option<String>,
    pub supply: u64,
    pub decimals: u8,
    pub is_token_2022: bool,
    pub has_transfer_hook: bool,
    pub has_transfer_fee: bool,
    pub has_permanent_delegate: bool,
    pub has_non_transferable: bool,
    pub top_holders_pct: f64,
    pub holder_count: u64,
}

/// Assess risk from mint data. Pure function, no IO.
pub fn assess_risk(mint: &str, data: &MintData) -> RiskReport {
    let mut reasons = Vec::new();
    let mut details = HashMap::new();

    // --- Mint Authority ---
    match &data.mint_authority {
        Some(auth) => {
            reasons.push(format!(
                "Mint authority is NOT revoked ({auth}) — supply can be inflated at will"
            ));
            details.insert("mint_authority".into(), auth.clone());
        }
        None => {
            details.insert("mint_authority".into(), "REVOKED (safe)".into());
        }
    }

    // --- Freeze Authority ---
    match &data.freeze_authority {
        Some(auth) => {
            reasons.push(format!(
                "Freeze authority is NOT revoked ({auth}) — accounts can be frozen"
            ));
            details.insert("freeze_authority".into(), auth.clone());
        }
        None => {
            details.insert("freeze_authority".into(), "REVOKED (safe)".into());
        }
    }

    // --- Supply ---
    details.insert("supply".into(), data.supply.to_string());
    details.insert("decimals".into(), data.decimals.to_string());

    // --- Token-2022 extensions ---
    if data.is_token_2022 {
        details.insert("token_standard".into(), "Token-2022".into());

        if data.has_transfer_hook {
            reasons.push(
                "Token-2022 transfer hook active — arbitrary program runs on every transfer".into(),
            );
            details.insert("transfer_hook".into(), "ACTIVE".into());
        } else {
            details.insert("transfer_hook".into(), "none".into());
        }

        if data.has_transfer_fee {
            reasons.push("Token-2022 transfer fee enabled — hidden fee on every transfer".into());
            details.insert("transfer_fee".into(), "ENABLED".into());
        } else {
            details.insert("transfer_fee".into(), "none".into());
        }

        if data.has_permanent_delegate {
            reasons.push(
                "Token-2022 permanent delegate — delegate can transfer/burn ANY holder's tokens"
                    .into(),
            );
            details.insert("permanent_delegate".into(), "ENABLED".into());
        } else {
            details.insert("permanent_delegate".into(), "none".into());
        }

        if data.has_non_transferable {
            reasons.push("Token-2022 non-transferable flag set — tokens cannot be moved".into());
            details.insert("non_transferable".into(), "ENABLED".into());
        } else {
            details.insert("non_transferable".into(), "none".into());
        }
    } else {
        details.insert("token_standard".into(), "SPL Token".into());
    }

    // --- Holder concentration ---
    if data.holder_count > 0 {
        details.insert("holder_count".into(), data.holder_count.to_string());
        details.insert(
            "top_holders_pct".into(),
            format!("{:.1}%", data.top_holders_pct),
        );

        if data.top_holders_pct > 80.0 {
            reasons.push(format!(
                "Extreme concentration: top holders own {:.1}% of supply",
                data.top_holders_pct
            ));
        } else if data.top_holders_pct > 50.0 {
            reasons.push(format!(
                "High concentration: top holders own {:.1}% of supply",
                data.top_holders_pct
            ));
        } else if data.top_holders_pct > 30.0 {
            reasons.push(format!(
                "Moderate concentration: top holders own {:.1}% of supply",
                data.top_holders_pct
            ));
        }
    }

    // --- Determine overall risk ---
    let risk_level = if reasons.is_empty() {
        RiskLevel::Green
    } else if reasons.iter().any(|r| {
        r.contains("Mint authority")
            || r.contains("permanent delegate")
            || r.contains("Extreme concentration")
    }) {
        RiskLevel::Red
    } else {
        RiskLevel::Amber
    };

    RiskReport {
        mint: mint.to_string(),
        symbol: String::new(), // filled by caller after RPC
        name: String::new(),
        risk_level,
        reasons,
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_mint() -> MintData {
        MintData::default()
    }

    #[test]
    fn green_safe_token() {
        let data = MintData {
            mint_authority: None,
            freeze_authority: None,
            supply: 1_000_000_000,
            decimals: 6,
            ..empty_mint()
        };
        let report = assess_risk("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", &data);
        assert_eq!(report.risk_level, RiskLevel::Green);
        assert!(report.reasons.is_empty());
    }

    #[test]
    fn red_mint_authority_active() {
        let data = MintData {
            mint_authority: Some("So11111111111111111111111111111111111111112".into()),
            freeze_authority: None,
            supply: 1_000_000,
            decimals: 9,
            ..empty_mint()
        };
        let report = assess_risk("FakeMintAddress11111111111111111111111111111111", &data);
        assert_eq!(report.risk_level, RiskLevel::Red);
        assert!(report.reasons.iter().any(|r| r.contains("Mint authority")));
    }

    #[test]
    fn red_permanent_delegate() {
        let data = MintData {
            mint_authority: None,
            freeze_authority: None,
            supply: 1_000_000,
            decimals: 6,
            is_token_2022: true,
            has_permanent_delegate: true,
            ..empty_mint()
        };
        let report = assess_risk("FakeMint2022", &data);
        assert_eq!(report.risk_level, RiskLevel::Red);
        assert!(
            report
                .reasons
                .iter()
                .any(|r| r.contains("permanent delegate"))
        );
    }

    #[test]
    fn amber_transfer_hook() {
        let data = MintData {
            mint_authority: None,
            freeze_authority: None,
            supply: 1_000_000,
            decimals: 6,
            is_token_2022: true,
            has_transfer_hook: true,
            ..empty_mint()
        };
        let report = assess_risk("HookToken", &data);
        assert_eq!(report.risk_level, RiskLevel::Amber);
    }

    #[test]
    fn amber_high_concentration() {
        let data = MintData {
            mint_authority: None,
            freeze_authority: None,
            supply: 1_000_000,
            decimals: 6,
            top_holders_pct: 65.0,
            holder_count: 100,
            ..empty_mint()
        };
        let report = assess_risk("ConcentratedToken", &data);
        assert_eq!(report.risk_level, RiskLevel::Amber);
        assert!(report.reasons.iter().any(|r| r.contains("concentration")));
    }

    #[test]
    fn red_freeze_authority_extreme_concentration() {
        let data = MintData {
            mint_authority: None,
            freeze_authority: Some("Auth111".into()),
            supply: 1_000_000,
            decimals: 6,
            top_holders_pct: 95.0,
            holder_count: 5,
            ..empty_mint()
        };
        let report = assess_risk("BadToken", &data);
        assert_eq!(report.risk_level, RiskLevel::Red);
    }

    #[test]
    fn config_defaults() {
        let cfg = RiskCheckConfig::from_section(&HashMap::new());
        assert_eq!(cfg.rpc_url, "https://api.mainnet-beta.solana.com");
        assert_eq!(cfg.max_holder_pct, 30.0);
    }

    #[test]
    fn config_custom() {
        let mut section = HashMap::new();
        section.insert("rpc_url".into(), "https://my-rpc.com".into());
        section.insert("max_holder_pct".into(), "50.0".into());
        let cfg = RiskCheckConfig::from_section(&section);
        assert_eq!(cfg.rpc_url, "https://my-rpc.com");
        assert_eq!(cfg.max_holder_pct, 50.0);
    }

    #[test]
    fn summary_format() {
        let data = MintData {
            mint_authority: None,
            freeze_authority: None,
            supply: 1_000_000,
            decimals: 6,
            ..empty_mint()
        };
        let mut report = assess_risk("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", &data);
        report.symbol = "USDC".into();
        report.name = "USD Coin".into();
        let summary = report.to_summary();
        assert!(summary.contains("[GREEN]"));
        assert!(summary.contains("USDC"));
    }
}
