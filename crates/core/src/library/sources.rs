//! Pure feed health for the nav and the group strip.
//!
//! The store already records the last refresh, its error and the quota. This
//! module turns those fields into the one status word the nav dot paints and
//! the quota parts the strip formats, so the two surfaces cannot disagree.

use crate::*;

/// The four states the group strip names. The nav dot paints the same state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupStatus {
    Fresh,
    Stale,
    Failed,
    Never,
}

/// The read-only snapshot the nav and the strip share. `last_refresh_at` is
/// kept so both can format the relative time without another store read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupHealth {
    pub status: GroupStatus,
    pub last_refresh_at: Option<i64>,
}

impl GroupHealth {
    pub fn from_last_refresh(status: GroupStatus, last_refresh_at: Option<i64>) -> Self {
        Self {
            status,
            last_refresh_at,
        }
    }
}

/// Fresh means refreshed at least once, no error, and still inside the
/// group's interval. Failed wins over the clock: a refresh that carried an
/// error is not fresh even when it just happened.
pub fn group_health(group: &Group, now: i64) -> GroupHealth {
    let status = if group.last_error.is_some() {
        GroupStatus::Failed
    } else {
        match group.last_refresh_at {
            None => GroupStatus::Never,
            Some(last)
                if group.interval_secs > 0 && now.saturating_sub(last) < group.interval_secs =>
            {
                GroupStatus::Fresh
            }
            Some(_) => GroupStatus::Stale,
        }
    };
    GroupHealth::from_last_refresh(status, group.last_refresh_at)
}

/// The quota numbers a group's link reported. The strip turns these into
/// localized `Used X of Y` and `Expires …` segments; the core keeps the raw
/// parts so it never owns UI copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupQuotaLine {
    pub used: Option<i64>,
    pub total: Option<i64>,
    pub expire_at: Option<i64>,
}

pub fn group_quota_line(group: &Group) -> Option<GroupQuotaLine> {
    if group.quota_used.is_none() && group.quota_total.is_none() && group.quota_expire.is_none() {
        return None;
    }
    Some(GroupQuotaLine {
        used: group.quota_used,
        total: group.quota_total,
        expire_at: group.quota_expire,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(last_refresh_at: Option<i64>, interval_secs: i64) -> Group {
        Group {
            id: "1".to_string(),
            name: "Feed".to_string(),
            url: Some(Secret::new("https://example.com/sub.txt")),
            auto_refresh: true,
            last_refresh_at,
            last_error: None,
            failures: Vec::new(),
            interval_secs,
            quota_used: None,
            quota_total: None,
            quota_expire: None,
        }
    }

    #[test]
    fn group_health_is_fresh_stale_failed_or_never() {
        let now = 10_000;
        assert_eq!(
            group_health(&group(Some(now - 10), 3_600), now).status,
            GroupStatus::Fresh
        );
        assert_eq!(
            group_health(&group(Some(now - 7_200), 3_600), now).status,
            GroupStatus::Stale
        );
        assert_eq!(
            group_health(&group(None, 3_600), now).status,
            GroupStatus::Never
        );
        let mut failed = group(Some(now - 10), 3_600);
        failed.last_error = Some("HTTP 403".to_string());
        assert_eq!(group_health(&failed, now).status, GroupStatus::Failed);
    }

    #[test]
    fn group_health_is_stale_past_the_interval() {
        let now = 10_000;
        assert_eq!(
            group_health(&group(Some(now - 3_599), 3_600), now).status,
            GroupStatus::Fresh,
            "one second inside the interval is fresh"
        );
        assert_eq!(
            group_health(&group(Some(now - 3_600), 3_600), now).status,
            GroupStatus::Stale,
            "the interval boundary is stale"
        );
        assert_eq!(
            group_health(&group(Some(now), 0), now).status,
            GroupStatus::Stale,
            "a zero interval has no fresh window"
        );
    }

    #[test]
    fn group_quota_line_keeps_raw_parts_and_skips_silent_groups() {
        let mut feed = group(Some(10_000), 3_600);
        assert_eq!(group_quota_line(&feed), None, "no quota, no line");

        feed.quota_used = Some(1_024);
        feed.quota_total = Some(4_096);
        feed.quota_expire = Some(96_400);
        assert_eq!(
            group_quota_line(&feed),
            Some(GroupQuotaLine {
                used: Some(1_024),
                total: Some(4_096),
                expire_at: Some(96_400),
            })
        );

        let mut expire_only = group(None, 3_600);
        expire_only.quota_expire = Some(96_400);
        assert_eq!(
            group_quota_line(&expire_only),
            Some(GroupQuotaLine {
                used: None,
                total: None,
                expire_at: Some(96_400),
            })
        );
    }
}
