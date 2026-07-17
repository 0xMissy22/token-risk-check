/// Solana RPC client — pure Rust, no wasm dependency.
/// Uses waki for HTTP when compiled to wasm, std::net for native tests.
use crate::risk::MintData;

#[derive(Debug)]
pub enum RpcError {
    Http(String),
    Parse(String),
    Rpc(String),
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RpcError::Http(e) => write!(f, "HTTP error: {e}"),
            RpcError::Parse(e) => write!(f, "Parse error: {e}"),
            RpcError::Rpc(e) => write!(f, "RPC error: {e}"),
        }
    }
}

pub fn fetch_mint_data(rpc_url: &str, mint: &str) -> Result<MintData, RpcError> {
    let account_resp = rpc_call(
        rpc_url,
        "getAccountInfo",
        &serde_json::json!([mint, {"encoding": "jsonParsed"}]),
    )?;

    let account_data = account_resp
        .get("result")
        .and_then(|r| r.get("value"))
        .ok_or_else(|| RpcError::Rpc("no value in getAccountInfo response".into()))?;

    if account_data.is_null() {
        return Err(RpcError::Rpc(format!("account {mint} not found")));
    }

    let parsed = account_data
        .get("data")
        .and_then(|d| d.get("parsed"))
        .ok_or_else(|| RpcError::Parse("missing parsed data".into()))?;

    let info = parsed
        .get("info")
        .ok_or_else(|| RpcError::Parse("missing info in parsed data".into()))?;

    let mint_authority = info
        .get("mintAuthority")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let freeze_authority = info
        .get("freezeAuthority")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let supply: u64 = info
        .get("supply")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let decimals: u8 = info
        .get("decimals")
        .and_then(|v| v.as_u64())
        .map(|v| v as u8)
        .unwrap_or(0);

    let is_token_2022 = account_data.get("owner").and_then(|v| v.as_str())
        == Some("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

    let (has_transfer_hook, has_transfer_fee, has_permanent_delegate, has_non_transferable) =
        if is_token_2022 {
            fetch_token_2022_extensions(rpc_url, mint)?
        } else {
            (false, false, false, false)
        };

    let (top_holders_pct, holder_count) = fetch_holder_distribution(rpc_url, mint)?;

    Ok(MintData {
        mint_authority,
        freeze_authority,
        supply,
        decimals,
        is_token_2022,
        has_transfer_hook,
        has_transfer_fee,
        has_permanent_delegate,
        has_non_transferable,
        top_holders_pct,
        holder_count,
    })
}

fn fetch_token_2022_extensions(
    rpc_url: &str,
    mint: &str,
) -> Result<(bool, bool, bool, bool), RpcError> {
    let resp = rpc_call(
        rpc_url,
        "getAccountInfo",
        &serde_json::json!([mint, {"encoding": "base64"}]),
    )?;

    let value = resp
        .get("result")
        .and_then(|r| r.get("value"))
        .ok_or_else(|| RpcError::Rpc("no value".into()))?;

    let data = value
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError::Parse("missing base64 data".into()))?;

    let decoded = base64_decode(data)?;

    let mut has_transfer_hook = false;
    let mut has_transfer_fee = false;
    let mut has_permanent_delegate = false;
    let mut has_non_transferable = false;

    // SPL Token-2022 TLV extensions start at offset 82
    if decoded.len() > 82 {
        let mut pos = 82;
        while pos + 4 < decoded.len() {
            let extension_type = u16::from_le_bytes([decoded[pos], decoded[pos + 1]]);
            let length = u16::from_le_bytes([decoded[pos + 2], decoded[pos + 3]]) as usize;

            if length == 0 || pos + 4 + length > decoded.len() {
                break;
            }

            match extension_type {
                14 => has_transfer_fee = true,       // TransferFeeConfig
                12 => has_transfer_hook = true,      // TransferHook
                18 => has_permanent_delegate = true, // PermanentDelegate
                9 => has_non_transferable = true,    // NonTransferable
                _ => {}
            }

            pos += 4 + length;
        }
    }

    Ok((
        has_transfer_hook,
        has_transfer_fee,
        has_permanent_delegate,
        has_non_transferable,
    ))
}

fn fetch_holder_distribution(rpc_url: &str, mint: &str) -> Result<(f64, u64), RpcError> {
    let resp = rpc_call(
        rpc_url,
        "getTokenLargestAccounts",
        &serde_json::json!([mint]),
    )?;

    let accounts = resp
        .get("result")
        .and_then(|r| r.get("value"))
        .and_then(|v| v.as_array())
        .ok_or_else(|| RpcError::Parse("missing value array in getTokenLargestAccounts".into()))?;

    let supply_resp = rpc_call(rpc_url, "getTokenSupply", &serde_json::json!([mint]))?;

    let total_supply: f64 = supply_resp
        .get("result")
        .and_then(|r| r.get("value"))
        .and_then(|v| v.get("uiAmount"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    if total_supply <= 0.0 {
        return Ok((0.0, accounts.len() as u64));
    }

    let mut top_sum: f64 = 0.0;
    for acct in accounts.iter().take(10) {
        if let Some(amount) = acct.get("uiAmount").and_then(|v| v.as_f64()) {
            top_sum += amount;
        }
    }

    let pct = (top_sum / total_supply) * 100.0;
    Ok((pct, accounts.len() as u64))
}

fn rpc_call(
    url: &str,
    method: &str,
    params: &serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });

    let body_str = serde_json::to_string(&body).map_err(|e| RpcError::Parse(e.to_string()))?;

    let resp = waki::Client::new()
        .post(url)
        .header("Content-Type", "application/json")
        .body(body_str.into_bytes())
        .connect_timeout(std::time::Duration::from_secs(10))
        .send()
        .map_err(|e| RpcError::Http(e.to_string()))?;

    let status = resp.status_code();
    if !(200..300).contains(&status) {
        return Err(RpcError::Http(format!("HTTP {status}")));
    }

    let bytes = resp.body().map_err(|e| RpcError::Http(e.to_string()))?;
    let v: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| RpcError::Parse(e.to_string()))?;

    if let Some(err) = v.get("error") {
        return Err(RpcError::Rpc(
            err.get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("unknown")
                .into(),
        ));
    }

    Ok(v)
}

fn base64_decode(input: &str) -> Result<Vec<u8>, RpcError> {
    const TABLE: [i8; 256] = build_base64_table();
    let input = input.trim_end_matches('=');
    let mut output = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;

    for &byte in input.as_bytes() {
        let val = TABLE[byte as usize];
        if val < 0 {
            return Err(RpcError::Parse(format!("invalid base64 char: {byte}")));
        }
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buf >> bits) as u8);
        }
    }
    Ok(output)
}

const fn build_base64_table() -> [i8; 256] {
    let mut table = [-1i8; 256];
    let chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut i = 0;
    while i < 64 {
        table[chars[i] as usize] = i as i8;
        i += 1;
    }
    table
}
