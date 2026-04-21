use anyhow::{Context, Result};
use reqwest::Client;
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct SlackSendResult {
    pub success: bool,
    pub attempts: u32,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
struct SlackPayload<'a> {
    text: &'a str,
}

pub async fn send_slack_message(
    webhook_url: &str,
    message: &str,
    timeout: Duration,
    retries: u32,
) -> Result<SlackSendResult> {
    let client = Client::builder()
        .timeout(timeout)
        .build()
        .context("failed building slack http client")?;

    let mut last_error = None;
    let max_attempts = retries.saturating_add(1).max(1);
    for attempt in 1..=max_attempts {
        let payload = SlackPayload { text: message };
        let send = client
            .post(webhook_url)
            .json(&payload)
            .send()
            .await
            .and_then(|r| r.error_for_status());

        match send {
            Ok(_) => {
                return Ok(SlackSendResult {
                    success: true,
                    attempts: attempt,
                    error: None,
                });
            }
            Err(err) => {
                last_error = Some(err.to_string());
                if attempt < max_attempts {
                    tokio::time::sleep(Duration::from_millis((attempt * 200) as u64)).await;
                }
            }
        }
    }

    Ok(SlackSendResult {
        success: false,
        attempts: max_attempts,
        error: last_error,
    })
}
