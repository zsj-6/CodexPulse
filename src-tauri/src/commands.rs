use crate::usage::{model::UsageSnapshot, watcher::UsageState};

#[tauri::command]
pub async fn get_usage_snapshot(
    state: tauri::State<'_, UsageState>,
) -> Result<Option<UsageSnapshot>, String> {
    get_usage_snapshot_from(&state).await
}

async fn get_usage_snapshot_from(state: &UsageState) -> Result<Option<UsageSnapshot>, String> {
    Ok(state.current().await)
}

#[cfg(test)]
mod tests {
    use crate::usage::{
        model::{TokenUsage, UsageSnapshot},
        watcher::UsageState,
    };

    use super::get_usage_snapshot_from;

    #[tokio::test]
    async fn returns_the_managed_usage_snapshot() {
        let state = UsageState::default();
        state
            .replace(UsageSnapshot {
                windows: Vec::new(),
                tokens: TokenUsage::default(),
                observed_at: 42,
                stale: false,
            })
            .await;

        assert_eq!(
            get_usage_snapshot_from(&state)
                .await
                .unwrap()
                .unwrap()
                .observed_at,
            42
        );
    }
}
