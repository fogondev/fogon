//! Export and import: the people-facing way memory leaves and enters the database.

use super::Brasa;
use super::ports::{Clock, EvidenceProvider, MemoryStore, Query};
use super::requests::BrasaError;
use super::service::{HUMAN, SCAN};
use crate::domain::{
    EntryId, EventKind, NewEntry, PORTABLE_VERSION, PortableEntry, Provenance, SpaceId, Tier,
    check_portable, redact_paths, rules, validate_text,
};

/// What an export holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exported {
    /// The entries that may leave, oldest first.
    pub entries: Vec<PortableEntry>,
    /// How many live lessons and rules were held back: tainted, contradicted, or with text that
    /// no longer passes validation (a secret, a link).
    pub held_back: usize,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Imported {
    /// The entries written.
    pub written: Vec<EntryId>,
    /// The written entries that came pinned, for the person to check.
    pub pinned: Vec<EntryId>,
    /// Records already present (same profile, tier and text), left alone.
    pub present: usize,
    /// Records refused, by their position in the input, with the reason.
    pub refused: Vec<(usize, String)>,
}

impl<S: MemoryStore, E: EvidenceProvider, C: Clock> Brasa<S, E, C> {
    /// The live lessons and rules of `space` that are safe to share: untainted, uncontradicted,
    /// not expired, with home directories stripped and the text validated again.
    ///
    /// # Errors
    /// A storage error.
    pub async fn export(&self, space: &SpaceId) -> Result<Exported, BrasaError> {
        let now = self.now();
        let query = Query::space(space.clone(), SCAN).tiers(&[Tier::Episodic, Tier::Semantic]);
        let mut live = self.store().find(&query).await?;
        live.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        let mut exported = Exported::default();
        for entry in live {
            let expired = entry.valid_until.is_some_and(|until| until < now);
            let safe = !entry.provenance.tainted && entry.contradictions == 0 && !expired;
            let text = validate_text(&redact_paths(&entry.text), self.limits());
            match (safe, text) {
                (true, Ok(text)) => exported.entries.push(PortableEntry {
                    brasa: PORTABLE_VERSION,
                    profile: entry.profile,
                    tier: entry.tier,
                    text,
                    pinned: entry.pinned,
                }),
                _ => exported.held_back += 1,
            }
        }
        Ok(exported)
    }

    /// A person imports `records` into `space`, read from `source` (named in the event log).
    /// Each text is validated like any other write; records already present are skipped. An
    /// imported lesson gets a fresh expiry; an imported rule has none. Imported entries carry
    /// no agent, task or evidence: they are the person's.
    ///
    /// # Errors
    /// A storage error. Unusable records are refused in the report, not errors.
    pub async fn import(
        &self,
        space: &SpaceId,
        records: Vec<(usize, PortableEntry)>,
        source: &str,
    ) -> Result<Imported, BrasaError> {
        let now = self.now();
        let mut imported = Imported::default();
        for (at, record) in records {
            if let Err(why) = check_portable(&record) {
                imported.refused.push((at, why));
                continue;
            }
            let text = match validate_text(&record.text, self.limits()) {
                Ok(text) => text,
                Err(why) => {
                    imported.refused.push((at, why.to_string()));
                    continue;
                }
            };
            let query = Query::space(space.clone(), SCAN)
                .profile(record.profile.clone())
                .tiers(&[record.tier]);
            let same = self.store().find(&query).await?;
            if same.iter().any(|e| e.text == text) {
                imported.present += 1;
                continue;
            }
            // Rules go into every pack of the profile: an import never grows them past the cap.
            let cap = self.policy().semantic_cap_bytes;
            if record.tier == Tier::Semantic && rules::semantic_bytes(&same) + text.len() > cap {
                imported.refused.push((
                    at,
                    format!(
                        "the rules of {} would pass {cap} bytes; consolidate them first",
                        record.profile
                    ),
                ));
                continue;
            }
            let valid_until =
                (record.tier == Tier::Episodic).then(|| rules::renewed_until(now, self.policy()));
            let entry = self
                .store()
                .insert(NewEntry {
                    space: space.clone(),
                    profile: record.profile,
                    tier: record.tier,
                    text,
                    provenance: Provenance {
                        agent: None,
                        task: None,
                        tainted: false,
                    },
                    evidence: Vec::new(),
                    supersedes: Vec::new(),
                    created_at: now,
                    valid_until,
                })
                .await?;
            if record.pinned {
                let mut pinned = entry.clone();
                pinned.pinned = true;
                self.store().update(&pinned).await?;
                imported.pinned.push(entry.id.clone());
            }
            self.log(
                space,
                EventKind::Written,
                Some(&entry.id),
                None,
                HUMAN,
                format!("imported from {source}"),
            )
            .await?;
            imported.written.push(entry.id);
        }
        Ok(imported)
    }
}
