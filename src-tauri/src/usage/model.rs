use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowanceWindow {
    pub id: String,
    pub used_percent: f64,
    pub remaining_percent: f64,
    pub window_minutes: u64,
    pub resets_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_output_tokens: u64,
    pub total_tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSnapshot {
    pub windows: Vec<AllowanceWindow>,
    pub tokens: TokenUsage,
    pub observed_at: i64,
    pub stale: bool,
}

impl AllowanceWindow {
    pub fn remaining_from_used(used: f64) -> f64 {
        (100.0 - used).clamp(0.0, 100.0)
    }
}

impl UsageSnapshot {
    pub fn most_constrained_window(&self) -> Option<&AllowanceWindow> {
        self.windows.iter().min_by(|a, b| {
            a.remaining_percent
                .total_cmp(&b.remaining_percent)
                .then_with(|| a.resets_at.cmp(&b.resets_at))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AllowanceWindow, TokenUsage, UsageSnapshot};

    impl AllowanceWindow {
        fn for_test(id: &str, window_minutes: u64, remaining_percent: f64, resets_at: i64) -> Self {
            Self {
                id: id.to_owned(),
                used_percent: 100.0 - remaining_percent,
                remaining_percent,
                window_minutes,
                resets_at,
            }
        }
    }

    impl UsageSnapshot {
        fn for_test(windows: Vec<AllowanceWindow>) -> Self {
            Self {
                windows,
                tokens: TokenUsage::default(),
                observed_at: 0,
                stale: false,
            }
        }
    }

    #[test]
    fn remaining_percent_is_clamped() {
        assert_eq!(AllowanceWindow::remaining_from_used(-5.0), 100.0);
        assert_eq!(AllowanceWindow::remaining_from_used(6.0), 94.0);
        assert_eq!(AllowanceWindow::remaining_from_used(120.0), 0.0);
    }

    #[test]
    fn selects_lowest_remaining_window() {
        let snapshot = UsageSnapshot::for_test(vec![
            AllowanceWindow::for_test("primary", 300, 75.0, 2_000),
            AllowanceWindow::for_test("secondary", 10_080, 20.0, 3_000),
        ]);
        assert_eq!(snapshot.most_constrained_window().unwrap().id, "secondary");
    }

    #[test]
    fn equally_constrained_windows_choose_the_earliest_reset() {
        let snapshot = UsageSnapshot::for_test(vec![
            AllowanceWindow::for_test("later", 300, 20.0, 3_000),
            AllowanceWindow::for_test("earlier", 10_080, 20.0, 2_000),
        ]);
        assert_eq!(snapshot.most_constrained_window().unwrap().id, "earlier");
    }
}
