use crate::model::DerivedAddress;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct CudaDeriveRequest {
    pub protocol_version: u32,
    pub seed_hex: String,
    pub chain: String,
    pub network: String,
    pub script_type: String,
    pub ethereum_type: String,
    pub tron_type: String,
    pub solana_type: String,
    pub account: u32,
    pub branch: u32,
    pub start_index: u32,
    pub count: usize,
    pub include_secrets: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CudaDeriveResponse {
    pub rows: Vec<DerivedAddress>,
}
