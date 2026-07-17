pub mod risk;
pub mod rpc;

#[cfg(target_family = "wasm")]
mod component {
    wit_bindgen::generate!({
        path: "wit/v0",
        world: "tool-plugin",
        features: ["plugins-wit-v0"],
    });

    use std::collections::HashMap;

    use crate::risk::{RiskCheckConfig, assess_risk};
    use crate::rpc::fetch_mint_data;
    use exports::zeroclaw::plugin::plugin_info::Guest as PluginInfo;
    use exports::zeroclaw::plugin::tool::{Guest as Tool, ToolResult};
    use zeroclaw::plugin::logging::{
        LogLevel, PluginAction, PluginEvent, PluginOutcome, log_record,
    };

    struct TokenRiskCheck;

    #[derive(serde::Deserialize)]
    struct ExecuteArgs {
        mint: String,
        #[serde(rename = "__config", default)]
        config: HashMap<String, String>,
    }

    impl PluginInfo for TokenRiskCheck {
        fn plugin_name() -> String {
            "token-risk-check".to_string()
        }
        fn plugin_version() -> String {
            "0.1.0".to_string()
        }
    }

    impl Tool for TokenRiskCheck {
        fn name() -> String {
            "token-risk-check".to_string()
        }

        fn description() -> String {
            "Check Solana token safety: mint/freeze authority status, Token-2022 extensions \
             (transfer hooks, fees, permanent delegate), and holder concentration. \
             Returns GREEN/AMBER/RED risk level with reasons."
                .to_string()
        }

        fn parameters_schema() -> String {
            serde_json::json!({
                "type": "object",
                "properties": {
                    "mint": {
                        "type": "string",
                        "description": "The SPL token mint address to check (base58)."
                    }
                },
                "required": ["mint"]
            })
            .to_string()
        }

        fn execute(args: String) -> Result<ToolResult, String> {
            let parsed: ExecuteArgs = match serde_json::from_str(&args) {
                Ok(a) => a,
                Err(e) => {
                    return Ok(ToolResult {
                        success: false,
                        output: String::new(),
                        error: Some(format!("invalid arguments: {e}")),
                    });
                }
            };

            let cfg = RiskCheckConfig::from_section(&parsed.config);

            let data = match fetch_mint_data(&cfg.rpc_url, &parsed.mint) {
                Ok(d) => d,
                Err(e) => {
                    return Ok(ToolResult {
                        success: false,
                        output: String::new(),
                        error: Some(format!("RPC error: {e}")),
                    });
                }
            };

            let report = assess_risk(&parsed.mint, &data);

            log_record(
                LogLevel::Info,
                &PluginEvent {
                    function_name: "token_risk_check::tool::execute".into(),
                    action: PluginAction::Complete,
                    outcome: Some(PluginOutcome::Success),
                    duration_ms: None,
                    attrs: Some(format!(
                        "{{\"risk\":\"{}\",\"mint\":\"{}\"}}",
                        report.risk_level, parsed.mint
                    )),
                    message: format!("risk check: {} = {}", parsed.mint, report.risk_level),
                },
            );

            Ok(ToolResult {
                success: true,
                output: report.to_summary(),
                error: None,
            })
        }
    }

    export!(TokenRiskCheck);
}
