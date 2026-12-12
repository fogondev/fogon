//! The use cases.

use super::ports::{
    Clock, ContextSource, EventQuery, EvidenceProvider, MemoryStore, NewProposal, Proposal,
    Quarantined, Query,
};
use super::requests::{
    BrasaError, CloseReport, CloseTask, Consolidate, Consolidated, Lesson, LessonFate, LessonLink,
    Note, Propose, Recall, SweepReport,
};
use crate::domain::rules::{self, check_consolidation, merged_evidence};
use crate::domain::{
    AgentId, ArchiveReason, ContextItem, ContextPack, ContextRequest, Entry, EntryId, EventKind,
    Evidence, ItemKind, Mode, NewEntry, NewEvent, Outcome, Policy, ProfileId, Provenance, SpaceId,
    TaskId, TextLimits, Tier, Timestamp, assemble, entry_label, render_profile_memory,
    validate_text,
};

/// The most entries one use case reads at once.
pub(super) const SCAN: usize = 10_000;
/// Episodic entries a full-text search may add to a pack.
const SEARCH_HITS: usize = 20;
/// Fewest characters of an entry.
const MIN_ENTRY_CHARS: usize = 10;
/// The actor name of Brasa's own rules in the event log.
const RULES: &str = "brasa";
/// The most proposals a space holds while they wait for a person.
pub(super) const MAX_PENDING: usize = 50;
/// The actor name of a person in the event log.
pub(super) const HUMAN: &str = "human";

/// What a closing run knows about itself.
struct Run<'a> {
    outcomes: &'a [Outcome],
    tainted: bool,
    now: Timestamp,
}

/// A lesson's validated text with the evidence that backs it.
struct Backed {
    text: String,
    evidence: Vec<Evidence>,
}

/// Brasa: memory and context for a team of agents.
///
/// Generic over its ports so the host chooses storage, evidence and time. Extra context comes
/// from [`ContextSource`]s added with [`Brasa::with_source`].
pub struct Brasa<S, E, C> {
    store: S,
    evidence: E,
    clock: C,
    policy: Policy,
    sources: Vec<Box<dyn ContextSource>>,
}

impl<S: MemoryStore, E: EvidenceProvider, C: Clock> Brasa<S, E, C> {
    /// Brasa over `store`, with outcomes from `evidence`, time from `clock` and the numbers of
    /// `policy`.
    pub fn new(store: S, evidence: E, clock: C, policy: Policy) -> Self {
        Self {
            store,
            evidence,
            clock,
            policy,
            sources: Vec::new(),
        }
    }

    /// Add a source of context for packs.
    #[must_use]
    pub fn with_source(mut self, source: Box<dyn ContextSource>) -> Self {
        self.sources.push(source);
        self
    }

    /// The policy in force.
    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Now, by the clock.
    pub(super) fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// The store, for reads the use cases do not cover.
    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    pub(super) fn limits(&self) -> TextLimits {
        TextLimits {
            min_chars: MIN_ENTRY_CHARS,
            max_chars: self.policy.max_entry_chars,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn log(
        &self,
        space: &SpaceId,
        kind: EventKind,
        entry: Option<&EntryId>,
        task: Option<&TaskId>,
        actor: &str,
        detail: impl Into<String>,
    ) -> Result<(), BrasaError> {
        self.store
            .record(NewEvent {
                space: space.clone(),
                kind,
                entry: entry.cloned(),
                task: task.cloned(),
                actor: actor.to_owned(),
                detail: detail.into(),
                at: self.clock.now(),
            })
            .await?;
        Ok(())
    }

    /// Whether `agent` already closed its part of `task`.
    async fn closed(
        &self,
        space: &SpaceId,
        task: &TaskId,
        agent: &AgentId,
    ) -> Result<bool, BrasaError> {
        let events = self
            .store
            .events(&EventQuery {
                space: space.clone(),
                entry: None,
                task: Some(task.clone()),
                kinds: vec![EventKind::Closed],
                limit: SCAN,
            })
            .await?;
        Ok(events.iter().any(|e| e.event.actor == agent.as_str()))
    }

    /// Whether `entry` was shown to an agent of `task`, in a pack or a search.
    async fn served_in(
        &self,
        space: &SpaceId,
        entry: &EntryId,
        task: &TaskId,
    ) -> Result<bool, BrasaError> {
        let events = self
            .store
            .events(&EventQuery {
                space: space.clone(),
                entry: Some(entry.clone()),
                task: Some(task.clone()),
                kinds: vec![EventKind::Served],
                limit: 1,
            })
            .await?;
        Ok(!events.is_empty())
    }

    /// Write a working note.
    ///
    /// # Errors
    /// [`BrasaError::Rejected`] when the text is refused (the refusal is logged),
    /// [`BrasaError::Limit`] when the agent already wrote [`Policy::max_notes_per_task`] notes in
    /// the task, [`BrasaError::Invalid`] when the agent already closed its part of the task, or a
    /// storage error.
    pub async fn note(&self, note: Note) -> Result<EntryId, BrasaError> {
        if self.closed(&note.space, &note.task, &note.agent).await? {
            return Err(BrasaError::Invalid(format!(
                "{} already closed its part of {}",
                note.agent, note.task
            )));
        }
        let text = match validate_text(&note.text, self.limits()) {
            Ok(text) => text,
            Err(rejection) => {
                let detail = format!("note refused: {rejection}");
                self.log(
                    &note.space,
                    EventKind::Rejected,
                    None,
                    Some(&note.task),
                    note.agent.as_str(),
                    detail,
                )
                .await?;
                return Err(rejection.into());
            }
        };
        let query = Query::space(note.space.clone(), SCAN)
            .profile(note.profile.clone())
            .tiers(&[Tier::Working])
            .task(note.task.clone());
        let written = self
            .store
            .find(&query)
            .await?
            .iter()
            .filter(|e| e.provenance.agent.as_ref() == Some(&note.agent))
            .count();
        if written >= self.policy.max_notes_per_task {
            return Err(BrasaError::Limit(format!(
                "{} working notes in {} already; at most {}",
                written, note.task, self.policy.max_notes_per_task
            )));
        }
        let entry = self
            .store
            .insert(NewEntry {
                space: note.space.clone(),
                profile: note.profile,
                tier: Tier::Working,
                text,
                provenance: Provenance {
                    agent: Some(note.agent.clone()),
                    task: Some(note.task.clone()),
                    tainted: note.tainted,
                },
                evidence: Vec::new(),
                supersedes: Vec::new(),
                created_at: self.clock.now(),
                valid_until: None,
            })
            .await?;
        self.log(
            &note.space,
            EventKind::Written,
            Some(&entry.id),
            Some(&note.task),
            note.agent.as_str(),
            "working note",
        )
        .await?;
        Ok(entry.id)
    }

    /// Close an agent's part of a task: archive its profile's working notes of the task, keep
    /// the lessons backed by the task's outcomes, and reinforce the memory it used if the task
    /// ended well.
    ///
    /// A run is tainted when the request says so or any working note of the task is tainted.
    /// What a tainted run learns is kept tainted and is never promoted; it cannot confirm
    /// existing entries, and its contradictions go to quarantine without hiding the entry.
    ///
    /// # Errors
    /// A storage error or [`BrasaError::Evidence`]. Lessons that are refused are reported in
    /// [`CloseReport::lessons`], not as errors.
    pub async fn close_task(&self, close: CloseTask) -> Result<CloseReport, BrasaError> {
        // One close per agent and task, claimed before anything else: otherwise repeated or
        // concurrent closes would bypass the lesson cap.
        let claim = NewEvent {
            space: close.space.clone(),
            kind: EventKind::Closed,
            entry: None,
            task: Some(close.task.clone()),
            actor: close.agent.to_string(),
            detail: format!("{} lessons", close.lessons.len()),
            at: self.clock.now(),
        };
        if self.store.record_once(claim).await?.is_none() {
            return Err(BrasaError::Invalid(format!(
                "{} already closed its part of {}",
                close.agent, close.task
            )));
        }
        let now = self.clock.now();
        let outcomes = self.evidence.outcomes(&close.task).await?;
        let notes_query = Query::space(close.space.clone(), SCAN)
            .profile(close.profile.clone())
            .tiers(&[Tier::Working])
            .task(close.task.clone());
        // Only the caller's notes: other agents of the profile may still be working on the task.
        let notes: Vec<Entry> = self
            .store
            .find(&notes_query)
            .await?
            .into_iter()
            .filter(|n| n.provenance.agent.as_ref() == Some(&close.agent))
            .collect();
        let tainted = close.tainted || notes.iter().any(|n| n.provenance.tainted);

        let mut report = CloseReport::default();
        for (i, lesson) in close.lessons.iter().enumerate() {
            let fate = if i >= self.policy.max_lessons_per_close {
                LessonFate::Dropped {
                    reason: format!(
                        "at most {} lessons per task",
                        self.policy.max_lessons_per_close
                    ),
                }
            } else {
                self.keep_lesson(
                    &close,
                    lesson,
                    &Run {
                        outcomes: &outcomes,
                        tainted,
                        now,
                    },
                )
                .await?
            };
            if let LessonFate::Dropped { reason } = &fate {
                self.log(
                    &close.space,
                    EventKind::Rejected,
                    None,
                    Some(&close.task),
                    close.agent.as_str(),
                    format!("lesson dropped: {reason}"),
                )
                .await?;
            }
            report.lessons.push(fate);
        }

        report.archived_notes = self.archive_notes(&close, &notes, now).await?;

        if rules::ended_well(&outcomes) {
            report.reinforced = self
                .reinforce(&close.space, &close.profile, &close.task, now)
                .await?;
        }
        Ok(report)
    }

    /// Archive the caller's working notes of a closed task.
    async fn archive_notes(
        &self,
        close: &CloseTask,
        notes: &[Entry],
        now: Timestamp,
    ) -> Result<usize, BrasaError> {
        for note in notes {
            self.store
                .archive(&close.space, &note.id, ArchiveReason::TaskClosed, now)
                .await?;
            self.log(
                &close.space,
                EventKind::Archived,
                Some(&note.id),
                Some(&close.task),
                RULES,
                "task closed",
            )
            .await?;
        }
        Ok(notes.len())
    }

    async fn keep_lesson(
        &self,
        close: &CloseTask,
        lesson: &Lesson,
        run: &Run<'_>,
    ) -> Result<LessonFate, BrasaError> {
        let Run {
            outcomes,
            tainted,
            now,
        } = *run;
        let text = match validate_text(&lesson.text, self.limits()) {
            Ok(text) => text,
            Err(rejection) => {
                return Ok(LessonFate::Dropped {
                    reason: rejection.to_string(),
                });
            }
        };
        let evidence = rules::supporting_evidence(&lesson.outcomes, outcomes);
        if evidence.is_empty() {
            return Ok(LessonFate::Dropped {
                reason: "no outcome of this task backs it".into(),
            });
        }
        let target = match &lesson.link {
            LessonLink::New => None,
            LessonLink::Confirms(id) | LessonLink::Contradicts(id) => {
                let found = self.store.get(&close.space, id).await?;
                match found {
                    Some(e) if e.profile == close.profile && e.tier != Tier::Working => {
                        // A lesson may only judge what the agent was shown in this task.
                        if !self.served_in(&close.space, id, &close.task).await? {
                            return Ok(LessonFate::Dropped {
                                reason: format!("entry {id} was not shown in this task"),
                            });
                        }
                        Some(e)
                    }
                    _ => {
                        return Ok(LessonFate::Dropped {
                            reason: format!("no live entry {id} of {} to link to", close.profile),
                        });
                    }
                }
            }
        };
        match (&lesson.link, target) {
            // A tainted run cannot vouch for memory others rely on: its confirmations are
            // dropped, so it can neither push an entry towards promotion nor taint a good one.
            (LessonLink::Confirms(id), Some(_)) if tainted => Ok(LessonFate::Dropped {
                reason: format!("a run that read untrusted text cannot confirm {id}"),
            }),
            (LessonLink::Confirms(_), Some(entry)) => {
                self.confirm(close, entry, evidence, now).await
            }
            (LessonLink::Contradicts(_), Some(entry)) => {
                self.contradict(close, entry, Backed { text, evidence }, run)
                    .await
            }
            _ => self.learn(close, Backed { text, evidence }, run).await,
        }
    }

    async fn confirm(
        &self,
        close: &CloseTask,
        mut entry: Entry,
        evidence: Vec<Evidence>,
        now: Timestamp,
    ) -> Result<LessonFate, BrasaError> {
        for e in evidence {
            if !entry.cites(&e.outcome) {
                entry.evidence.push(e);
            }
        }
        entry.updated_at = now;
        if entry.tier == Tier::Episodic {
            entry.valid_until = Some(rules::renewed_until(now, &self.policy));
        }
        self.store.update(&entry).await?;
        self.log(
            &close.space,
            EventKind::Confirmed,
            Some(&entry.id),
            Some(&close.task),
            close.agent.as_str(),
            "confirmed by a lesson",
        )
        .await?;
        Ok(LessonFate::Confirmed { entry: entry.id })
    }

    async fn contradict(
        &self,
        close: &CloseTask,
        mut entry: Entry,
        lesson: Backed,
        run: &Run<'_>,
    ) -> Result<LessonFate, BrasaError> {
        let agent = close.agent.as_str();
        // A tainted contradiction is kept for a person to read but does not hide the entry, or
        // anyone able to taint a run could switch good memory off.
        // Nor does it hide an entry a person pinned.
        if !run.tainted && !entry.pinned {
            entry.contradictions = entry.contradictions.saturating_add(1);
            self.store.update(&entry).await?;
            self.log(
                &close.space,
                EventKind::Contradicted,
                Some(&entry.id),
                Some(&close.task),
                agent,
                "contradicted by a lesson",
            )
            .await?;
        }
        let reason = if run.tainted {
            "contradicts a live entry (tainted run)"
        } else {
            "contradicts a live entry"
        };
        self.store
            .quarantine(Quarantined {
                space: close.space.clone(),
                profile: close.profile.clone(),
                text: lesson.text,
                task: Some(close.task.clone()),
                about: Some(entry.id.clone()),
                evidence: lesson.evidence,
                reason: reason.into(),
                at: run.now,
            })
            .await?;
        self.log(
            &close.space,
            EventKind::Quarantined,
            Some(&entry.id),
            Some(&close.task),
            agent,
            "the contradicting lesson",
        )
        .await?;
        Ok(LessonFate::Quarantined { entry: entry.id })
    }

    async fn learn(
        &self,
        close: &CloseTask,
        lesson: Backed,
        run: &Run<'_>,
    ) -> Result<LessonFate, BrasaError> {
        let entry = self
            .store
            .insert(NewEntry {
                space: close.space.clone(),
                profile: close.profile.clone(),
                tier: Tier::Episodic,
                text: lesson.text,
                provenance: Provenance {
                    agent: Some(close.agent.clone()),
                    task: Some(close.task.clone()),
                    tainted: run.tainted,
                },
                evidence: lesson.evidence,
                supersedes: Vec::new(),
                created_at: run.now,
                valid_until: Some(rules::renewed_until(run.now, &self.policy)),
            })
            .await?;
        self.log(
            &close.space,
            EventKind::Written,
            Some(&entry.id),
            Some(&close.task),
            close.agent.as_str(),
            "lesson kept",
        )
        .await?;
        Ok(LessonFate::Kept { entry: entry.id })
    }

    /// Extend the life of the profile's episodic entries served in `task`.
    async fn reinforce(
        &self,
        space: &SpaceId,
        profile: &ProfileId,
        task: &TaskId,
        now: Timestamp,
    ) -> Result<Vec<EntryId>, BrasaError> {
        let served = self
            .store
            .events(&EventQuery {
                space: space.clone(),
                entry: None,
                task: Some(task.clone()),
                kinds: vec![EventKind::Served],
                limit: SCAN,
            })
            .await?;
        let mut ids: Vec<EntryId> = served.into_iter().filter_map(|e| e.event.entry).collect();
        ids.sort();
        ids.dedup();
        let mut reinforced = Vec::new();
        for id in ids {
            let Some(mut entry) = self.store.get(space, &id).await? else {
                continue;
            };
            if entry.tier != Tier::Episodic || &entry.profile != profile {
                continue;
            }
            entry.valid_until = Some(rules::renewed_until(now, &self.policy));
            entry.updated_at = now;
            self.store.update(&entry).await?;
            self.log(
                space,
                EventKind::Reinforced,
                Some(&id),
                Some(task),
                RULES,
                "used in a task that ended well",
            )
            .await?;
            reinforced.push(id);
        }
        Ok(reinforced)
    }

    /// Apply the time-based rules to `space`: archive expired episodic entries and promote
    /// those that qualify (or, in supervised mode, record that they would be promoted).
    ///
    /// # Errors
    /// A storage error.
    pub async fn sweep(&self, space: &SpaceId) -> Result<SweepReport, BrasaError> {
        let now = self.clock.now();
        let mut report = SweepReport::default();
        let live = self.store.find(&Query::space(space.clone(), SCAN)).await?;
        let mut semantic: Vec<Entry> = live
            .iter()
            .filter(|e| e.tier == Tier::Semantic)
            .cloned()
            .collect();
        for entry in live.iter().filter(|e| e.tier == Tier::Episodic) {
            if rules::expired(entry, now) {
                self.store
                    .archive(space, &entry.id, ArchiveReason::Expired, now)
                    .await?;
                self.log(
                    space,
                    EventKind::Archived,
                    Some(&entry.id),
                    None,
                    RULES,
                    "expired unconfirmed",
                )
                .await?;
                report.expired.push(entry.id.clone());
                continue;
            }
            if rules::promotion(entry, &self.policy).is_err() {
                continue;
            }
            let of_profile: Vec<Entry> = semantic
                .iter()
                .filter(|s| s.profile == entry.profile)
                .cloned()
                .collect();
            if rules::needs_consolidation(&of_profile, &self.policy) {
                if !report.needs_consolidation.contains(&entry.profile) {
                    report.needs_consolidation.push(entry.profile.clone());
                }
                continue;
            }
            if let Some(promoted) = self.promote(space, entry, now, &mut report).await? {
                semantic.push(promoted);
            }
        }
        Ok(report)
    }

    /// Promote `entry`, or in supervised mode record once that it would be promoted. Returns
    /// the promoted entry.
    async fn promote(
        &self,
        space: &SpaceId,
        entry: &Entry,
        now: Timestamp,
        report: &mut SweepReport,
    ) -> Result<Option<Entry>, BrasaError> {
        let why = format!(
            "{} tasks, {} gate verdicts",
            entry.confirming_tasks(),
            entry.gate_verdicts()
        );
        match self.policy.mode {
            Mode::Autonomous => {
                let mut promoted = entry.clone();
                promoted.tier = Tier::Semantic;
                promoted.valid_until = None;
                promoted.updated_at = now;
                self.store.update(&promoted).await?;
                self.log(
                    space,
                    EventKind::Promoted,
                    Some(&entry.id),
                    None,
                    RULES,
                    why,
                )
                .await?;
                report.promoted.push(entry.id.clone());
                Ok(Some(promoted))
            }
            Mode::Supervised => {
                let seen = self
                    .store
                    .events(&EventQuery {
                        space: space.clone(),
                        entry: Some(entry.id.clone()),
                        task: None,
                        kinds: vec![EventKind::WouldPromote],
                        limit: 1,
                    })
                    .await?;
                if seen.is_empty() {
                    self.log(
                        space,
                        EventKind::WouldPromote,
                        Some(&entry.id),
                        None,
                        RULES,
                        why,
                    )
                    .await?;
                }
                report.would_promote.push(entry.id.clone());
                Ok(None)
            }
        }
    }

    /// Merge semantic entries of a profile into one shorter entry, when its semantic memory has
    /// reached the cap. A tainted run is refused. In supervised mode the proposal goes to
    /// quarantine and memory is unchanged.
    ///
    /// # Errors
    /// [`BrasaError::Tainted`] for a tainted run, [`BrasaError::Invalid`] when the profile is
    /// under its cap, [`BrasaError::NotFound`] when an entry is not a live entry of the profile,
    /// [`BrasaError::Consolidation`] when the merge is not acceptable, a refused text, or a
    /// storage error.
    pub async fn consolidate(&self, request: Consolidate) -> Result<Consolidated, BrasaError> {
        if request.tainted {
            return Err(BrasaError::Tainted("consolidate memory"));
        }
        let now = self.clock.now();
        let text = validate_text(&request.text, self.limits())?;
        let semantic_query = Query::space(request.space.clone(), SCAN)
            .profile(request.profile.clone())
            .tiers(&[Tier::Semantic]);
        let semantic = self.store.find(&semantic_query).await?;
        if !rules::needs_consolidation(&semantic, &self.policy) {
            return Err(BrasaError::Invalid(format!(
                "the semantic memory of {} is under its cap; nothing to consolidate",
                request.profile
            )));
        }
        let mut replaced = Vec::with_capacity(request.replaces.len());
        for id in &request.replaces {
            match self.store.get(&request.space, id).await? {
                Some(entry) if entry.profile == request.profile => replaced.push(entry),
                _ => return Err(BrasaError::NotFound(id.to_string())),
            }
        }
        check_consolidation(&replaced, &text)?;
        if self.policy.mode == Mode::Supervised {
            self.record_consolidation(&request, text, &replaced, now)
                .await?;
            return Ok(Consolidated::Recorded);
        }
        self.apply_consolidation(&request, text, &replaced, now)
            .await
    }

    /// Supervised mode: put the merge in quarantine for a person to compare.
    async fn record_consolidation(
        &self,
        request: &Consolidate,
        text: String,
        replaced: &[Entry],
        now: Timestamp,
    ) -> Result<(), BrasaError> {
        let ids: Vec<String> = request.replaces.iter().map(ToString::to_string).collect();
        self.store
            .quarantine(Quarantined {
                space: request.space.clone(),
                profile: request.profile.clone(),
                text,
                task: None,
                about: None,
                evidence: merged_evidence(replaced),
                reason: format!(
                    "consolidation proposal (supervised mode): replaces {}",
                    ids.join(", ")
                ),
                at: now,
            })
            .await?;
        let detail = format!("would merge {}", ids.join(", "));
        self.log(
            &request.space,
            EventKind::WouldConsolidate,
            None,
            None,
            request.agent.as_str(),
            detail,
        )
        .await?;
        Ok(())
    }

    /// Autonomous mode: write the merged entry and archive the ones it replaces.
    async fn apply_consolidation(
        &self,
        request: &Consolidate,
        text: String,
        replaced: &[Entry],
        now: Timestamp,
    ) -> Result<Consolidated, BrasaError> {
        let ids: Vec<String> = request.replaces.iter().map(ToString::to_string).collect();
        let entry = self
            .store
            .insert(NewEntry {
                space: request.space.clone(),
                profile: request.profile.clone(),
                tier: Tier::Semantic,
                text,
                provenance: Provenance {
                    agent: Some(request.agent.clone()),
                    task: None,
                    tainted: replaced.iter().any(|e| e.provenance.tainted),
                },
                evidence: merged_evidence(replaced),
                supersedes: request.replaces.clone(),
                created_at: now,
                valid_until: None,
            })
            .await?;
        for old in replaced {
            self.store
                .archive(&request.space, &old.id, ArchiveReason::Superseded, now)
                .await?;
            self.log(
                &request.space,
                EventKind::Archived,
                Some(&old.id),
                None,
                request.agent.as_str(),
                format!("superseded by {}", entry.id),
            )
            .await?;
        }
        let detail = format!("merged {}", ids.join(", "));
        self.log(
            &request.space,
            EventKind::Consolidated,
            Some(&entry.id),
            None,
            request.agent.as_str(),
            detail,
        )
        .await?;
        Ok(Consolidated::Applied { entry: entry.id })
    }

    /// The context pack for a run: the profile's semantic memory, the task's working notes, the
    /// most relevant episodic memory, and the items of every host source, within budget.
    ///
    /// Contradicted entries are left out. Every memory entry that makes it in is logged as
    /// served, so it can be reinforced if the task ends well. A failing host source adds a
    /// pointer saying so instead of failing the pack.
    ///
    /// # Errors
    /// A storage error.
    pub async fn context_pack(&self, request: &ContextRequest) -> Result<ContextPack, BrasaError> {
        if request.query.chars().count() > Recall::MAX_QUERY {
            return Err(BrasaError::Invalid(format!(
                "the query is longer than {} characters",
                Recall::MAX_QUERY
            )));
        }
        let mut items = self.memory_items(request).await?;
        let mut failures = Vec::new();
        for source in &self.sources {
            match source.gather(request).await {
                Ok(found) => items.extend(found),
                Err(error) => failures.push(format!("{} unavailable: {error}", source.name())),
            }
        }
        let mut pack = assemble(items, request.budget_tokens, request.since);
        pack.pointers.extend(failures);
        for id in pack.entries() {
            self.log(
                &request.space,
                EventKind::Served,
                Some(&id),
                request.task.as_ref(),
                RULES,
                "context pack",
            )
            .await?;
        }
        Ok(pack)
    }

    async fn memory_items(&self, request: &ContextRequest) -> Result<Vec<ContextItem>, BrasaError> {
        let base = Query::space(request.space.clone(), SCAN).profile(request.profile.clone());
        let mut entries: Vec<(Entry, i64)> = Vec::new();
        for entry in self
            .store
            .find(&base.clone().tiers(&[Tier::Semantic]))
            .await?
        {
            entries.push((entry, 0));
        }
        if let Some(task) = &request.task {
            for entry in self
                .store
                .find(
                    &base
                        .clone()
                        .tiers(&[Tier::Working, Tier::Episodic])
                        .task(task.clone()),
                )
                .await?
            {
                entries.push((entry, 0));
            }
        }
        let query = request.query.trim();
        if !query.is_empty() {
            let mut search = base.clone().tiers(&[Tier::Episodic]).text(query);
            search.limit = SEARCH_HITS;
            let hits = self.store.find(&search).await?;
            let total = i64::try_from(hits.len()).unwrap_or(i64::MAX);
            for (rank, entry) in hits.into_iter().enumerate() {
                if !entries.iter().any(|(e, _)| e.id == entry.id) {
                    entries.push((entry, total - i64::try_from(rank).unwrap_or(0)));
                }
            }
        }
        let task = request.task.as_ref();
        Ok(entries
            .into_iter()
            .filter(|(e, _)| e.contradictions == 0)
            .map(|(entry, score)| ContextItem {
                kind: ItemKind::Memory(entry.tier),
                label: entry_label(&entry),
                pointer: format!(
                    "memory entry {} ({}): ask with recall",
                    entry.id, entry.tier
                ),
                must: entry.tier == Tier::Semantic,
                linked: task.is_some_and(|t| {
                    entry.provenance.task.as_ref() == Some(t)
                        || entry.evidence.iter().any(|e| &e.task == t)
                }),
                at: entry.updated_at,
                score,
                text: entry.text,
                entry: Some(entry.id),
            })
            .collect())
    }

    /// Search a profile's live memory: semantic and episodic entries matching the words, and the
    /// working notes of the task. With no words, the semantic entries and the task's entries.
    /// Contradicted entries are left out; every entry returned is logged as served.
    ///
    /// # Errors
    /// [`BrasaError::Invalid`] for a query or limit out of range, or a storage error.
    pub async fn recall(&self, request: &Recall) -> Result<Vec<Entry>, BrasaError> {
        let query = request.query.trim();
        if query.chars().count() > Recall::MAX_QUERY {
            return Err(BrasaError::Invalid(format!(
                "the query is longer than {} characters",
                Recall::MAX_QUERY
            )));
        }
        if request.limit == 0 || request.limit > Recall::MAX_LIMIT {
            return Err(BrasaError::Invalid(format!(
                "the limit must be between 1 and {}",
                Recall::MAX_LIMIT
            )));
        }
        let base = Query::space(request.space.clone(), SCAN).profile(request.profile.clone());
        let mut searches = Vec::new();
        if query.is_empty() {
            searches.push(base.clone().tiers(&[Tier::Semantic]));
        } else {
            searches.push(
                base.clone()
                    .tiers(&[Tier::Semantic, Tier::Episodic])
                    .text(query),
            );
        }
        if let Some(task) = &request.task {
            let tiers = if query.is_empty() {
                vec![Tier::Working, Tier::Episodic]
            } else {
                vec![Tier::Working]
            };
            let mut search = base.clone().tiers(&tiers).task(task.clone());
            if !query.is_empty() {
                search = search.text(query);
            }
            searches.push(search);
        }
        let mut found: Vec<Entry> = Vec::new();
        for search in searches {
            for entry in self.store.find(&search).await? {
                if entry.contradictions == 0 && !found.iter().any(|e| e.id == entry.id) {
                    found.push(entry);
                }
            }
        }
        found.truncate(request.limit);
        for entry in &found {
            self.log(
                &request.space,
                EventKind::Served,
                Some(&entry.id),
                request.task.as_ref(),
                RULES,
                "recall",
            )
            .await?;
        }
        Ok(found)
    }

    /// The outcomes of a task so far, as the host reports them: what a reflection may cite.
    ///
    /// # Errors
    /// The host could not report them.
    pub async fn outcomes(&self, task: &TaskId) -> Result<Vec<Outcome>, BrasaError> {
        Ok(self.evidence.outcomes(task).await?)
    }

    /// A profile's long-term memory as Markdown, framed as data, for the agent runtime to load
    /// at start. Contradicted entries are left out.
    ///
    /// # Errors
    /// A storage error.
    pub async fn profile_memory(
        &self,
        space: &SpaceId,
        profile: &ProfileId,
    ) -> Result<String, BrasaError> {
        let query = Query::space(space.clone(), SCAN)
            .profile(profile.clone())
            .tiers(&[Tier::Semantic]);
        let mut semantic: Vec<Entry> = self
            .store
            .find(&query)
            .await?
            .into_iter()
            .filter(|e| e.contradictions == 0)
            .collect();
        semantic.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        Ok(render_profile_memory(profile, &semantic))
    }

    /// Live entries of a profile in one tier, for people to look at.
    ///
    /// # Errors
    /// A storage error.
    pub async fn show(
        &self,
        space: &SpaceId,
        profile: Option<&ProfileId>,
        tier: Tier,
    ) -> Result<Vec<Entry>, BrasaError> {
        let mut query = Query::space(space.clone(), SCAN).tiers(&[tier]);
        query.profile = profile.cloned();
        Ok(self.store.find(&query).await?)
    }

    /// A person forgets an entry: it moves to the archive.
    ///
    /// # Errors
    /// [`BrasaError::NotFound`] or a storage error.
    pub async fn forget(
        &self,
        space: &SpaceId,
        id: &EntryId,
        reason: &str,
    ) -> Result<(), BrasaError> {
        if self.store.get(space, id).await?.is_none() {
            return Err(BrasaError::NotFound(id.to_string()));
        }
        self.store
            .archive(space, id, ArchiveReason::Forgotten, self.clock.now())
            .await?;
        self.log(space, EventKind::Forgotten, Some(id), None, HUMAN, reason)
            .await
    }

    /// A person pins or unpins an entry. A pinned entry never expires and is never merged away.
    ///
    /// # Errors
    /// [`BrasaError::NotFound`] or a storage error.
    pub async fn pin(&self, space: &SpaceId, id: &EntryId, pinned: bool) -> Result<(), BrasaError> {
        let Some(mut entry) = self.store.get(space, id).await? else {
            return Err(BrasaError::NotFound(id.to_string()));
        };
        if entry.pinned == pinned {
            return Ok(());
        }
        entry.pinned = pinned;
        self.store.update(&entry).await?;
        let kind = if pinned {
            EventKind::Pinned
        } else {
            EventKind::Unpinned
        };
        self.log(space, kind, Some(id), None, HUMAN, "").await
    }

    /// A person clears the contradictions of an entry, so it is served and can be promoted again.
    ///
    /// # Errors
    /// [`BrasaError::NotFound`] or a storage error.
    pub async fn resolve(
        &self,
        space: &SpaceId,
        id: &EntryId,
        reason: &str,
    ) -> Result<(), BrasaError> {
        let Some(mut entry) = self.store.get(space, id).await? else {
            return Err(BrasaError::NotFound(id.to_string()));
        };
        entry.contradictions = 0;
        self.store.update(&entry).await?;
        self.log(
            space,
            EventKind::Confirmed,
            Some(id),
            None,
            HUMAN,
            format!("contradictions resolved: {reason}"),
        )
        .await
    }

    /// An agent proposes an entry for a space only a person writes. Nothing of it is memory
    /// until [`Brasa::approve`]: no entry, no pack, no search sees it.
    ///
    /// # Errors
    /// [`BrasaError::Tainted`] when the run read untrusted text (nothing is kept, not even the
    /// proposal), [`BrasaError::Rejected`] when the text is refused, [`BrasaError::Limit`] when
    /// the space already holds the most proposals one space may hold (50), or a storage error.
    pub async fn propose(&self, propose: Propose) -> Result<i64, BrasaError> {
        if propose.tainted {
            return Err(BrasaError::Tainted("propose for this memory"));
        }
        let text = match validate_text(&propose.text, self.limits()) {
            Ok(text) => text,
            Err(rejection) => {
                self.log(
                    &propose.space,
                    EventKind::Rejected,
                    None,
                    Some(&propose.task),
                    propose.agent.as_str(),
                    format!("proposal refused: {rejection}"),
                )
                .await?;
                return Err(rejection.into());
            }
        };
        if self
            .store
            .proposals(&propose.space, MAX_PENDING)
            .await?
            .len()
            >= MAX_PENDING
        {
            return Err(BrasaError::Limit(format!(
                "{MAX_PENDING} proposals wait for a person already; they decide before more come"
            )));
        }
        let kept = self
            .store
            .add_proposal(NewProposal {
                space: propose.space.clone(),
                profile: propose.profile,
                agent: propose.agent.clone(),
                task: Some(propose.task.clone()),
                text,
                at: self.clock.now(),
            })
            .await?;
        self.log(
            &propose.space,
            EventKind::Proposed,
            None,
            Some(&propose.task),
            propose.agent.as_str(),
            format!("proposal {}", kept.id),
        )
        .await?;
        Ok(kept.id)
    }

    /// The proposals of `space` that wait for a person, oldest first.
    ///
    /// # Errors
    /// A storage error.
    pub async fn proposals(&self, space: &SpaceId) -> Result<Vec<Proposal>, BrasaError> {
        Ok(self.store.proposals(space, MAX_PENDING).await?)
    }

    /// A person approves a proposal: it becomes a pinned semantic entry of the space, so it never
    /// expires and every pack of the space carries it (a person's word is the promotion rule).
    ///
    /// # Errors
    /// [`BrasaError::NotFound`] when no such proposal waits in `space` (it was decided already),
    /// or a storage error.
    pub async fn approve(&self, space: &SpaceId, id: i64) -> Result<EntryId, BrasaError> {
        let Some(taken) = self.store.take_proposal(space, id).await? else {
            return Err(BrasaError::NotFound(format!("proposal {id}")));
        };
        let proposal = taken.proposal.clone();
        let now = self.clock.now();
        let inserted = self
            .store
            .insert(NewEntry {
                space: proposal.space.clone(),
                profile: proposal.profile,
                tier: Tier::Semantic,
                text: proposal.text,
                provenance: Provenance {
                    agent: Some(proposal.agent),
                    task: proposal.task.clone(),
                    tainted: false,
                },
                evidence: Vec::new(),
                supersedes: Vec::new(),
                created_at: now,
                valid_until: None,
            })
            .await;
        let entry = match inserted {
            Ok(entry) => entry,
            Err(error) => {
                // Not decided after all: the person can try again.
                let _ = self.store.add_proposal(taken.proposal).await;
                return Err(error.into());
            }
        };
        self.pin(space, &entry.id, true).await?;
        self.log(
            space,
            EventKind::Approved,
            Some(&entry.id),
            proposal.task.as_ref(),
            HUMAN,
            format!("proposal {id}"),
        )
        .await?;
        Ok(entry.id)
    }

    /// A person rejects a proposal: it is discarded and nothing joins memory.
    ///
    /// # Errors
    /// [`BrasaError::NotFound`] when no such proposal waits in `space`, or a storage error.
    pub async fn reject(&self, space: &SpaceId, id: i64) -> Result<(), BrasaError> {
        let Some(taken) = self.store.take_proposal(space, id).await? else {
            return Err(BrasaError::NotFound(format!("proposal {id}")));
        };
        self.log(
            space,
            EventKind::Declined,
            None,
            taken.proposal.task.as_ref(),
            HUMAN,
            format!("proposal {id}"),
        )
        .await
    }
}
