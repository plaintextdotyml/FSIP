//! Ratings (`feedback@1`, level 1, change 2027-01-J): one rating per author and
//! item. The author is an HMAC over `sub` with a server secret (never the `sub`
//! itself); only the value and time are stored.

use super::StoreResult;

/// Ratings.
pub trait RatingStore: Send + Sync {
    /// Sets or replaces the author's rating.
    fn put_rating(&self, item: &str, author: &str, value: i64, at: i64) -> StoreResult<()>;
    /// Own rating (value, time).
    fn get_rating(&self, item: &str, author: &str) -> StoreResult<Option<(i64, i64)>>;
    /// Deletes one's own rating; `true` if there was one.
    fn delete_rating(&self, item: &str, author: &str) -> StoreResult<bool>;
    /// Distribution: (value, count).
    fn histogram(&self, item: &str) -> StoreResult<Vec<(i64, u64)>>;
    /// Deletes all ratings of an author (`erase`, account deletion); count.
    fn erase_author(&self, author: &str) -> StoreResult<u64>;
}
