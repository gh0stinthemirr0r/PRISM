//! Stopping a login that switches keep rejecting.
//!
//! The account behind a login usually lives in a directory that counts failures. A wrong
//! password on 200 switches would lock it within seconds, for everything else that uses it.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::error::{Code, Error, Result};

/// How many switches may reject a login that none has accepted yet.
const ENOUGH: usize = 3;

/// Logins that were stopped. Schedules leave them alone until they are changed or work again.
pub(crate) type Stopped = Mutex<HashSet<i64>>;

/// How the logins of one job are doing, by credential.
pub(crate) type Used = Mutex<HashMap<i64, Arc<Login>>>;

pub(crate) struct Logins<'a> {
    stopped: &'a Stopped,
    used: &'a Used,
    /// Somebody is waiting for this job, and may know that the login works now.
    by_hand: bool,
}

pub(crate) struct Login {
    credential: i64,
    /// One permit for every attempt that may still fail.
    turns: Semaphore,
    rejected: AtomicUsize,
    accepted: AtomicBool,
}

/// An attempt that may be made now.
pub(crate) struct Turn<'a> {
    login: &'a Login,
    permit: SemaphorePermit<'a>,
}

impl<'a> Logins<'a> {
    pub fn new(stopped: &'a Stopped, used: &'a Used, by_hand: bool) -> Self {
        Self { stopped, used, by_hand }
    }

    pub fn of(&self, credential: i64) -> Arc<Login> {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let login = used.entry(credential).or_insert_with(|| {
            let login = Login {
                credential,
                turns: Semaphore::new(ENOUGH),
                rejected: AtomicUsize::new(0),
                accepted: AtomicBool::new(false),
            };
            if !self.by_hand && lock(self.stopped).contains(&credential) {
                login.turns.close();
            }
            Arc::new(login)
        });
        login.clone()
    }

    /// Note how an attempt went.
    pub fn done<T>(&self, turn: Turn<'_>, result: &Result<T>) {
        let login = turn.login;
        match result {
            Ok(_) => {
                if !login.accepted.swap(true, Ordering::AcqRel) {
                    // It works, so there is nothing to be careful about any more.
                    login.turns.add_permits(Semaphore::MAX_PERMITS / 2);
                    lock(self.stopped).remove(&login.credential);
                }
            }
            Err(e) if e.code == Code::AuthFailed && !login.accepted.load(Ordering::Acquire) => {
                turn.permit.forget();
                if login.rejected.fetch_add(1, Ordering::AcqRel) + 1 == ENOUGH {
                    login.turns.close();
                    lock(self.stopped).insert(login.credential);
                }
            }
            Err(_) => {}
        }
    }
}

impl Login {
    /// Wait until the login may be tried. Until a switch has accepted it, only a few may
    /// find out at the same time that it is wrong.
    pub async fn turn(&self) -> Result<Turn<'_>> {
        let permit = self.turns.acquire().await.map_err(|_| {
            Error::new(
                Code::Busy,
                format!("Not tried, because {ENOUGH} switches rejected this login."),
            )
            .hint("More attempts could lock the account. Check the credential, then read again.")
        })?;
        Ok(Turn { login: self, permit })
    }
}

pub(crate) fn lock(stopped: &Stopped) -> std::sync::MutexGuard<'_, HashSet<i64>> {
    stopped.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong() -> Result<()> {
        Err(Error::new(Code::AuthFailed, "rejected"))
    }

    fn gone() -> Result<()> {
        Err(Error::new(Code::Unreachable, "gone"))
    }

    async fn attempt(logins: &Logins<'_>, result: Result<()>) -> bool {
        let login = logins.of(7);
        let turn = tokio::time::timeout(std::time::Duration::from_secs(5), login.turn()).await;
        let Ok(turn) = turn.expect("nobody waits forever") else { return false };
        logins.done(turn, &result);
        true
    }

    #[tokio::test]
    async fn a_login_is_stopped_after_three_rejections_and_schedules_remember_it() {
        let (stopped, jobs) = (Stopped::default(), [(); 4].map(|()| Used::default()));
        let job = Logins::new(&stopped, &jobs[0], true);
        for result in [gone(), wrong(), gone(), wrong(), gone(), wrong()] {
            assert!(attempt(&job, result).await);
        }
        assert!(!attempt(&job, Ok(())).await, "a fourth switch is not asked");

        let nightly = Logins::new(&stopped, &jobs[1], false);
        assert!(!attempt(&nightly, Ok(())).await, "nobody has changed it since");
        let again = Logins::new(&stopped, &jobs[2], true);
        assert!(attempt(&again, Ok(())).await, "a person may know better");
        let nightly = Logins::new(&stopped, &jobs[3], false);
        assert!(attempt(&nightly, Ok(())).await, "and it works again");
    }

    #[tokio::test]
    async fn a_login_that_works_somewhere_is_not_held_back() {
        let (stopped, used) = (Stopped::default(), Used::default());
        let job = Logins::new(&stopped, &used, false);
        assert!(attempt(&job, wrong()).await && attempt(&job, Ok(())).await);
        for _ in 0..20 {
            assert!(attempt(&job, wrong()).await, "some switches have a login of their own");
        }
        assert!(lock(&stopped).is_empty());
    }

    #[tokio::test]
    async fn only_three_switches_try_an_unknown_login_at_a_time() {
        let (stopped, used) = (Stopped::default(), Used::default());
        let job = Logins::new(&stopped, &used, true);
        let login = job.of(7);
        let turns = [login.turn().await, login.turn().await, login.turn().await];
        assert!(turns.iter().all(Result::is_ok));
        let soon = std::time::Duration::from_millis(20);
        assert!(tokio::time::timeout(soon, login.turn()).await.is_err(), "the fourth waits");
        let [first, ..] = turns;
        job.done(first.unwrap(), &Ok(()));
        assert!(tokio::time::timeout(soon, login.turn()).await.is_ok(), "until one is accepted");
    }
}
