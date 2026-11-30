//! Key reminders: accounts added long ago are due for a new key on their websites.
//!
//! - An account is due once [`Account::created_at`] is at least the chosen number of days ago. Accounts in Recently
//!   Deleted are never due. Replacing a key means adding the new one (a new account) and deleting the old one.
//! - Due accounts show in a category of this device's own ([`CATEGORY_ID`]): worked out from the accounts and this
//!   device's settings whenever it shows, never stored in the vault, so it is not synced or exported, cannot be renamed,
//!   and is not there while no account is due.
//! - A reminder repeats every [`REPEAT`] while accounts stay due, and comes sooner when another account falls due.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use uuid::Uuid;

use crate::model::Account;

/// The category of due accounts (never in the vault).
pub const CATEGORY_ID: Uuid = Uuid::from_u128(0x5afa_7c0d_e5e1_4e77_9b1d_6e3a_0f4b_2d01);
/// The choices for how old an account is when it falls due (days).
pub const DAYS: [u32; 4] = [30, 60, 180, 360];
pub const DEFAULT_DAYS: u32 = 180;
/// How long until a reminder about the same accounts comes again.
pub const REPEAT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The accounts at least `days` old at `now`, not in Recently Deleted, in vault order.
pub fn due(accounts: &[Account], now: SystemTime, days: u32) -> Vec<&Account> {
    let age = Duration::from_secs(u64::from(days) * 24 * 60 * 60);
    accounts.iter().filter(|a| !a.is_deleted() && now.duration_since(a.created_at).is_ok_and(|d| d >= age)).collect()
}

/// When the last reminder was shown and how new the newest account it was about is (Unix ms; 0 for none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub at_ms: i64,
    pub newest_ms: i64,
}

/// Whether to remind about `due` at `now` after `shown`: the first time, again after [`REPEAT`], or sooner when an
/// account newer than the last reminder's newest has fallen due. Returns what to record when it reminds.
pub fn remind(due: &[&Account], shown: Shown, now: SystemTime) -> Option<Shown> {
    let newest = due.iter().map(|a| ms(a.created_at)).max()?;
    let now = ms(now);
    let repeat = REPEAT.as_millis() as i64;
    (shown.at_ms == 0 || now - shown.at_ms >= repeat || now < shown.at_ms || newest > shown.newest_ms)
        .then_some(Shown { at_ms: now, newest_ms: newest })
}

fn ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{OtpType, TotpAlgorithm};

    const DAY: u64 = 24 * 60 * 60;

    fn at(days: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_700_000_000 + days * DAY)
    }

    fn account(n: u128, added: u64) -> Account {
        Account {
            id: Uuid::from_u128(n),
            issuer: format!("Issuer {n}"),
            username: "user".into(),
            secret: "JBSWY3DPEHPK3PXP".into(),
            otp_type: OtpType::Totp,
            algorithm: TotpAlgorithm::Sha1,
            digits: 6,
            period: 30,
            created_at: at(added),
            added_by: "manual".into(),
            website: None,
            icon: None,
            deleted_at: None,
        }
    }

    fn ids(accounts: &[&Account]) -> Vec<Uuid> {
        accounts.iter().map(|a| a.id).collect()
    }

    #[test]
    fn due_counts_whole_days_and_skips_recently_deleted() {
        let mut deleted = account(3, 0);
        deleted.deleted_at = Some(at(100));
        let accounts = [account(1, 0), account(2, 21), deleted];
        assert_eq!(ids(&due(&accounts, at(200), 180)), [Uuid::from_u128(1)]);
        assert_eq!(ids(&due(&accounts, at(201), 180)), [Uuid::from_u128(1), Uuid::from_u128(2)]);
        assert!(due(&accounts, at(179), 180).is_empty());
    }

    #[test]
    fn reminders_come_first_weekly_and_when_another_falls_due() {
        let accounts = [account(1, 0), account(2, 30)];
        let now = at(200);
        let first = remind(&due(&accounts, now, 180), Shown::default(), now).unwrap();
        assert_eq!(remind(&due(&accounts, at(206), 180), first, at(206)), None);
        assert!(remind(&due(&accounts, at(207), 180), first, at(207)).is_some());
        // Account 2 falls due on day 210: a reminder comes before the week is up.
        let later = remind(&due(&accounts, at(205), 180), first, at(205));
        assert_eq!(later, None);
        let next = remind(&due(&accounts, at(210), 180), first, at(210)).unwrap();
        assert!(next.newest_ms > first.newest_ms);
        assert_eq!(remind(&[], first, at(300)), None);
    }
}
