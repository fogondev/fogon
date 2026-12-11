//! The run tracker: the work directory of each run in flight, which the guard-refusal cards need
//! (D59). It is a state machine over plain values: `plan` says what to read, [`fetch`] reads it (no
//! lock is held while it does), and `apply` stores the result.

use std::collections::{HashMap, HashSet, VecDeque};

use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::line::application::{LineError, RunMessageSource};

/// The most runs read in one cycle.
const READS_PER_CYCLE: usize = 20;
/// A run whose reads fail this many cycles in a row is given up.
const MAX_FAILURES: u32 = 3;
/// The most given-up run IDs remembered.
const GIVEN_UP: usize = 500;

/// A run of a factory agent as the last snapshot shows it.
#[derive(Debug, Clone)]
pub(crate) struct Live {
    pub(crate) run: String,
    pub(crate) issue: RemoteId,
    /// The issue's key (`FOGO-12`), for the approval cards.
    pub(crate) issue_key: String,
    pub(crate) agent: String,
    pub(crate) created_at: Timestamp,
    pub(crate) in_flight: bool,
}

struct Tracked {
    run: String,
    issue: RemoteId,
    work_dir: Option<String>,
    failures: u32,
}

/// What to read for one run.
pub(crate) struct Job {
    run: String,
    issue: RemoteId,
    work_dir: Option<String>,
    /// The run is over: this is its last read.
    last: bool,
}

/// What reading one run gave.
pub(crate) enum Read {
    /// Not read: the run has no work directory yet and is not over.
    Waiting,
    Failed(LineError),
    Done {
        work_dir: Option<String>,
    },
}

#[derive(Default)]
pub(crate) struct Tracker {
    /// Tracked runs in reading order.
    queue: Vec<Tracked>,
    given_up: VecDeque<String>,
}

impl Tracker {
    /// Drops the runs that left `live`, starts tracking the new in-flight ones (oldest first) and
    /// returns what to read this cycle.
    pub(crate) fn plan(&mut self, live: &[Live]) -> Vec<Job> {
        let by_run: HashMap<&str, &Live> = live.iter().map(|l| (l.run.as_str(), l)).collect();
        self.queue.retain(|t| by_run.contains_key(t.run.as_str()));
        let known: HashSet<&str> = self.queue.iter().map(|t| t.run.as_str()).collect();
        let mut fresh: Vec<&Live> = live
            .iter()
            .filter(|l| l.in_flight && !known.contains(l.run.as_str()) && !self.is_given_up(&l.run))
            .collect();
        fresh.sort_by(|a, b| (a.created_at, &a.run).cmp(&(b.created_at, &b.run)));
        self.queue.extend(fresh.into_iter().map(|l| Tracked {
            run: l.run.clone(),
            issue: l.issue.clone(),
            work_dir: None,
            failures: 0,
        }));
        self.queue
            .iter()
            .take(READS_PER_CYCLE)
            .map(|t| Job {
                run: t.run.clone(),
                issue: t.issue.clone(),
                work_dir: t.work_dir.clone(),
                last: by_run.get(t.run.as_str()).is_some_and(|l| !l.in_flight),
            })
            .collect()
    }

    fn is_given_up(&self, run: &str) -> bool {
        self.given_up.iter().any(|id| id == run)
    }

    fn give_up(&mut self, run: &str) {
        self.queue.retain(|t| t.run != run);
        if !self.is_given_up(run) {
            if self.given_up.len() == GIVEN_UP {
                self.given_up.pop_front();
            }
            self.given_up.push_back(run.to_owned());
        }
    }

    /// Stores what the reads gave, in the order of `jobs`. Runs that were read go to the back of the queue, the failed ones
    /// last, so a run that always fails cannot keep newer ones waiting.
    pub(crate) fn apply(&mut self, reads: Vec<(Job, Read)>) {
        let (mut waiting, mut read_ok, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for (job, read) in reads {
            let Some(at) = self.queue.iter().position(|t| t.run == job.run) else {
                continue;
            };
            match read {
                Read::Waiting => waiting.push(self.queue.remove(at)),
                Read::Failed(LineError::NotFound) => self.give_up(&job.run),
                Read::Failed(LineError::Failed) => {
                    let mut tracked = self.queue.remove(at);
                    tracked.failures += 1;
                    if tracked.failures >= MAX_FAILURES {
                        self.give_up(&tracked.run);
                    } else {
                        failed.push(tracked);
                    }
                }
                Read::Done { work_dir } => {
                    let mut tracked = self.queue.remove(at);
                    tracked.failures = 0;
                    tracked.work_dir = work_dir;
                    if !job.last {
                        read_ok.push(tracked);
                    }
                }
            }
        }
        self.queue.extend(read_ok);
        self.queue.extend(waiting);
        self.queue.extend(failed);
    }

    /// The work directory of each tracked run that has one.
    pub(crate) fn work_dirs(&self) -> HashMap<String, String> {
        self.queue
            .iter()
            .filter_map(|t| Some((t.run.clone(), t.work_dir.clone()?)))
            .collect()
    }
}

/// Reads one job: the run's work directory when it is not known yet. Holds
/// no lock; the caller applies the result.
pub(crate) async fn fetch(source: &dyn RunMessageSource, job: &Job) -> Read {
    let Ok(run) = RemoteId::new(job.run.as_str()) else {
        return Read::Failed(LineError::Failed);
    };
    let work_dir = match &job.work_dir {
        Some(dir) => Some(dir.clone()),
        None => match source.run_work_dir(&job.issue, &run).await {
            Ok(dir) => dir,
            Err(error) => return Read::Failed(error),
        },
    };
    if work_dir.is_none() && !job.last {
        return Read::Waiting;
    }
    Read::Done { work_dir }
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
