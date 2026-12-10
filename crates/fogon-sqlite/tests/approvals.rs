//! The approval cards in the state database, through the `ApprovalStore` port only: one card per
//! (station, kind, subject) and day, a decision made once, and a card that survives a restart.

#![allow(clippy::expect_used)] // a test helper may panic

use fogon_core::approval::application::{ApprovalStore, NewRefusal, Status};
use fogon_core::approval::domain::Kind;
use fogon_core::factory::domain::StateScope;
use fogon_sqlite::SqliteStateStore;
use sqlx::ConnectOptions;
use sqlx::Row;
use sqlx::sqlite::SqliteConnectOptions;

const DAY: i64 = 86_400_000;

fn scope(value: &str) -> StateScope {
    StateScope::new(value).expect("scope")
}

fn refusal(station: &str, subject: Option<&str>, at: i64) -> NewRefusal {
    NewRefusal {
        station: station.to_owned(),
        role: "developer".to_owned(),
        issue: Some("FOGO-1".to_owned()),
        run: "run-1".to_owned(),
        kind: if subject.is_some() {
            Kind::Command
        } else {
            Kind::Structural
        },
        subject: subject.map(str::to_owned),
        allowable: subject.is_some(),
        at,
    }
}

async fn open(path: &std::path::Path) -> SqliteStateStore {
    SqliteStateStore::open(path).await.expect("open")
}

#[tokio::test]
async fn a_refusal_makes_one_card_and_repeats_of_the_day_count_on_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open(&dir.path().join("state.db")).await;
    let ws = scope("ws");
    let first = store
        .record_refusal(
            &ws,
            &refusal("dev", Some("pnpm"), 10 * DAY + 5),
            10 * DAY,
            true,
        )
        .await
        .expect("first");
    assert!(first.created);
    assert_eq!((first.card.count, first.card.status), (1, Status::Open));
    let again = store
        .record_refusal(
            &ws,
            &refusal("dev", Some("pnpm"), 10 * DAY + 9),
            10 * DAY,
            true,
        )
        .await
        .expect("again");
    assert!(!again.created);
    assert_eq!(
        (again.card.id.as_str(), again.card.count),
        (first.card.id.as_str(), 2)
    );
    assert_eq!(again.card.refused_at, 10 * DAY + 9);
    // Another station, another subject, a structural one and another day are other cards.
    for other in [
        refusal("ops", Some("pnpm"), 10 * DAY + 10),
        refusal("dev", Some("cargo"), 10 * DAY + 10),
        refusal("dev", None, 10 * DAY + 10),
        refusal("dev", Some("pnpm"), 11 * DAY + 1),
    ] {
        let day = other.at - other.at % DAY;
        let recorded = store
            .record_refusal(&ws, &other, day, true)
            .await
            .expect("other");
        assert!(recorded.created, "{other:?}");
    }
    let structural = store
        .record_refusal(&ws, &refusal("dev", None, 10 * DAY + 20), 10 * DAY, true)
        .await
        .expect("structural again");
    assert!(!structural.created, "a null subject is one subject too");
    assert_eq!(structural.card.count, 2);
    assert_eq!(store.cards(&ws, None).await.expect("all").len(), 5);
}

#[tokio::test]
async fn a_repeat_that_is_not_counted_leaves_the_card_as_it_was() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open(&dir.path().join("state.db")).await;
    let ws = scope("ws");
    let first = store
        .record_refusal(&ws, &refusal("dev", Some("pnpm"), DAY + 1), DAY, true)
        .await
        .expect("first");
    let reread = store
        .record_refusal(&ws, &refusal("dev", Some("pnpm"), DAY + 99), DAY, false)
        .await
        .expect("reread");
    assert!(!reread.created);
    assert_eq!(reread.card, first.card);
}

#[tokio::test]
async fn a_card_is_decided_once_and_installed_only_after_it_was_allowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open(&dir.path().join("state.db")).await;
    let ws = scope("ws");
    let id = store
        .record_refusal(&ws, &refusal("dev", Some("pnpm"), DAY + 1), DAY, true)
        .await
        .expect("card")
        .card
        .id;
    assert!(!store.mark_installed(&ws, &id, 5).await.expect("open card"));
    assert!(
        store
            .decide_card(&ws, &id, Status::Allowed, 7)
            .await
            .expect("allow")
    );
    assert!(
        !store
            .decide_card(&ws, &id, Status::Dismissed, 8)
            .await
            .expect("twice")
    );
    assert!(store.mark_installed(&ws, &id, 9).await.expect("installed"));
    assert!(store.mark_installed(&ws, &id, 10).await.expect("again"));
    let card = store.card(&ws, &id).await.expect("read").expect("there");
    assert_eq!(
        (card.status, card.decided_at, card.installed_at),
        (Status::Allowed, Some(7), Some(9))
    );
    assert!(
        store
            .card(&scope("other"), &id)
            .await
            .expect("read")
            .is_none()
    );
    assert!(
        !store
            .decide_card(&scope("other"), &id, Status::Dismissed, 1)
            .await
            .expect("scope")
    );
    assert!(
        store
            .card(&ws, "no-such-card")
            .await
            .expect("read")
            .is_none()
    );
}

#[tokio::test]
async fn cards_are_listed_by_status_newest_first_and_survive_a_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let ws = scope("ws");
    let ids: Vec<String> = {
        let store = open(&path).await;
        let mut ids = Vec::new();
        for (subject, at) in [("a", DAY + 1), ("b", DAY + 3), ("c", DAY + 2)] {
            let card = store
                .record_refusal(&ws, &refusal("dev", Some(subject), at), DAY, true)
                .await
                .expect("card")
                .card;
            ids.push(card.id);
        }
        assert!(
            store
                .decide_card(&ws, &ids[0], Status::Dismissed, 50)
                .await
                .expect("dismiss")
        );
        ids
    };
    let store = open(&path).await;
    let open_ids: Vec<String> = store
        .cards(&ws, Some(Status::Open))
        .await
        .expect("open")
        .into_iter()
        .map(|card| card.id)
        .collect();
    assert_eq!(open_ids, [ids[1].clone(), ids[2].clone()]);
    let dismissed = store
        .cards(&ws, Some(Status::Dismissed))
        .await
        .expect("dismissed");
    assert_eq!(dismissed.len(), 1);
    assert_eq!(dismissed[0].decided_at, Some(50));
    assert_eq!(
        store
            .cards(&ws, Some(Status::Allowed))
            .await
            .expect("allowed"),
        []
    );
}

#[tokio::test]
async fn nothing_of_the_command_is_stored() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let store = open(&path).await;
    store
        .record_refusal(
            &scope("ws"),
            &refusal("dev", Some("pnpm"), DAY + 1),
            DAY,
            true,
        )
        .await
        .expect("card");
    let mut conn = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .expect("connect");
    let columns: Vec<String> = sqlx::query("SELECT name FROM pragma_table_info('approval_cards')")
        .fetch_all(&mut conn)
        .await
        .expect("columns")
        .iter()
        .map(|row| row.get::<String, _>(0))
        .collect();
    assert_eq!(
        columns,
        [
            "id",
            "scope",
            "station",
            "role",
            "issue",
            "run",
            "kind",
            "subject",
            "allowable",
            "count",
            "refused_at",
            "status",
            "decided_at",
            "installed_at"
        ]
    );
}

#[tokio::test]
async fn a_refusal_after_an_allow_neither_creates_nor_reopens_a_card_until_it_is_installed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open(&dir.path().join("state.db")).await;
    let ws = scope("ws");
    let id = store
        .record_refusal(&ws, &refusal("dev", Some("pnpm"), DAY + 1), DAY, true)
        .await
        .expect("card")
        .card
        .id;
    assert!(
        store
            .decide_card(&ws, &id, Status::Allowed, DAY + 2)
            .await
            .expect("allow")
    );
    // The same day and the next day: the allowed card, still allowed, no new one.
    for at in [DAY + 3, 3 * DAY + 3] {
        let day = at - at % DAY;
        let again = store
            .record_refusal(&ws, &refusal("dev", Some("pnpm"), at), day, true)
            .await
            .expect("again");
        assert!(!again.created, "{at}");
        assert_eq!(
            (again.card.id.as_str(), again.card.status),
            (id.as_str(), Status::Allowed)
        );
    }
    assert_eq!(
        store.cards(&ws, Some(Status::Open)).await.expect("open"),
        []
    );
    // Once installed, a later refusal is a real new one.
    assert!(
        store
            .mark_installed(&ws, &id, 4 * DAY)
            .await
            .expect("installed")
    );
    let later = store
        .record_refusal(
            &ws,
            &refusal("dev", Some("pnpm"), 5 * DAY + 1),
            5 * DAY,
            true,
        )
        .await
        .expect("later");
    assert!(later.created);
    assert_ne!(later.card.id, id);
}
