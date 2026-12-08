mod common;

use chrono::{DateTime, Duration, Utc};
use common::{Harness, card, config, prompts};
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{DeckSummary, Outcome, Stage, Tools},
};

fn due(r: &fsrs_mcp::tools::ReviewResult) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&r.due).unwrap().into()
}

/// Adds one card and returns its id.
async fn one_card(h: &Harness) -> i64 {
    let r = h
        .add_cards("kanji", vec![card("山", &["mountain", "mount"])])
        .await
        .unwrap();
    r.created[0]
}

#[tokio::test]
async fn new_cards_come_back_in_creation_order_with_everything_needed_to_quiz() {
    let h = Harness::new();
    let mut tagged = card("日 (meaning)", &["sun", "day"]);
    tagged.tags = vec!["n5".into()];
    h.add_cards("kanji", vec![tagged]).await.unwrap();
    h.add_cards("rust", vec![card("Immutable binding keyword", &["let"])])
        .await
        .unwrap();
    h.add_cards("kanji", vec![card("山", &["mountain"])])
        .await
        .unwrap();

    let due = h.get_due(None, None, None).await.unwrap();

    assert_eq!(
        prompts(&due),
        vec!["日 (meaning)", "Immutable binding keyword", "山"]
    );
    let first = &due[0];
    assert!(first.id > 0);
    assert_eq!(first.deck, "kanji");
    assert_eq!(first.answers, vec!["sun", "day"]);
    assert_eq!(first.tags, vec!["n5"]);
}

#[tokio::test]
async fn deck_and_tag_filters_narrow_the_cards() {
    let h = Harness::new();
    let mut n5 = card("日", &["sun"]);
    n5.tags = vec!["n5".into(), "nature".into()];
    let mut n4 = card("森", &["forest"]);
    n4.tags = vec!["n4".into(), "nature".into()];
    h.add_cards("kanji", vec![n5, n4]).await.unwrap();
    let mut rust = card("Immutable binding keyword", &["let"]);
    rust.tags = vec!["n5".into()];
    h.add_cards("rust", vec![rust]).await.unwrap();

    let in_kanji = h.get_due(Some(" kanji "), None, None).await.unwrap();
    let tagged_n5 = h.get_due(None, Some("n5"), None).await.unwrap();
    let both = h
        .get_due(Some("kanji"), Some("nature"), None)
        .await
        .unwrap();

    assert_eq!(prompts(&in_kanji), vec!["日", "森"]);
    assert_eq!(prompts(&tagged_n5), vec!["日", "Immutable binding keyword"]);
    assert_eq!(prompts(&both), vec!["日", "森"]);
}

#[tokio::test]
async fn limit_defaults_to_10_and_is_capped_at_100() {
    // A cap above 120 so the daily new-card cap doesn't hide the limit.
    let config = Config {
        new_per_day: 200,
        ..config()
    };
    let h = Harness::with(Store::open_in_memory().unwrap(), config);
    let cards = (1..=120)
        .map(|i| card(&format!("card {i}"), &["x"]))
        .collect();
    h.add_cards("big", cards).await.unwrap();

    assert_eq!(h.get_due(None, None, None).await.unwrap().len(), 10);
    assert_eq!(h.get_due(None, None, Some(3)).await.unwrap().len(), 3);
    assert_eq!(h.get_due(None, None, Some(500)).await.unwrap().len(), 100);
}

#[tokio::test]
async fn a_pass_schedules_the_card_later_and_shows_the_answers() {
    let h = Harness::new();
    let id = one_card(&h).await;

    let r = h.review(id, true).await.unwrap();

    assert_eq!(r.result, Outcome::Pass);
    assert_eq!(r.answers, vec!["mountain", "mount"]);
    assert_eq!(due(&r), h.now() + Duration::minutes(10));
    assert_eq!(r.interval, "10 minutes");
    assert!(h.get_due(None, None, None).await.unwrap().is_empty());
    h.advance(Duration::minutes(10));
    assert_eq!(
        prompts(&h.get_due(None, None, None).await.unwrap()),
        vec!["山"]
    );
}

#[tokio::test]
async fn due_reviews_come_before_new_cards_oldest_due_first() {
    let h = Harness::new();
    let r = h
        .add_cards(
            "kanji",
            vec![
                card("日", &["sun"]),
                card("山", &["mountain"]),
                card("川", &["river"]),
                card("木", &["tree"]),
            ],
        )
        .await
        .unwrap();
    let [sun, mountain, ..] = r.created[..] else {
        panic!()
    };
    // mountain is due in 10 minutes, sun one minute after.
    h.review(mountain, true).await.unwrap();
    h.advance(Duration::minutes(1));
    h.review(sun, true).await.unwrap();
    h.advance(Duration::minutes(15));

    let cards = h.get_due(None, None, None).await.unwrap();

    assert_eq!(prompts(&cards), vec!["山", "日", "川", "木"]);
}

#[tokio::test]
async fn repeated_passes_give_longer_intervals() {
    let h = Harness::new();
    let id = one_card(&h).await;

    let mut intervals = vec![];
    for _ in 0..4 {
        let r = h.review(id, true).await.unwrap();
        h.advance(due(&r) - h.now());
        intervals.push(r.interval);
    }

    // Learning step, then 4 and 15 days with rs-fsrs defaults at 90% retention.
    assert_eq!(intervals[..3], ["10 minutes", "4 days", "15 days"]);
    let last: i64 = intervals[3].trim_end_matches(" days").parse().unwrap();
    assert!(last > 15, "{intervals:?}");
}

#[tokio::test]
async fn a_fail_brings_a_known_card_back_within_minutes() {
    let h = Harness::new();
    let id = one_card(&h).await;
    for _ in 0..3 {
        let r = h.review(id, true).await.unwrap();
        h.advance(due(&r) - h.now());
    }

    let r = h.review(id, false).await.unwrap();

    assert_eq!(r.result, Outcome::Fail);
    assert_eq!(r.answers, vec!["mountain", "mount"]);
    assert_eq!(r.interval, "5 minutes");
    assert!(h.get_due(None, None, None).await.unwrap().is_empty());
    h.advance(Duration::minutes(5));
    assert_eq!(
        prompts(&h.get_due(None, None, None).await.unwrap()),
        vec!["山"]
    );
}

#[tokio::test]
async fn reviewing_an_unknown_card_is_an_error() {
    let h = Harness::new();
    one_card(&h).await;

    let err = h.review(999, true).await.unwrap_err();

    assert!(err.contains("999"), "{err}");
}

#[tokio::test]
async fn a_higher_desired_retention_gives_shorter_intervals() {
    let h = Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            desired_retention: 0.97,
            ..config()
        },
    );
    let id = one_card(&h).await;
    let r = h.review(id, true).await.unwrap();
    h.advance(due(&r) - h.now());

    let r = h.review(id, true).await.unwrap();

    assert_eq!(r.interval, "1 day", "4 days at the default 0.9");
}

#[tokio::test]
async fn list_decks_counts_reviews_due_now() {
    let h = Harness::new();
    let r = h
        .add_cards(
            "kanji",
            vec![
                card("日", &["sun"]),
                card("山", &["mountain"]),
                card("川", &["river"]),
            ],
        )
        .await
        .unwrap();
    h.add_cards("rust", vec![card("Immutable binding keyword", &["let"])])
        .await
        .unwrap();
    h.review(r.created[0], true).await.unwrap();
    h.review(r.created[1], false).await.unwrap();
    h.advance(Duration::minutes(5));

    let decks = h.list_decks().await.unwrap();

    assert_eq!(
        decks,
        vec![
            DeckSummary {
                deck: "kanji".into(),
                total: 3,
                new: 1,
                due: 1,
                new_per_day: 20,
                new_today: 1
            },
            DeckSummary {
                deck: "rust".into(),
                total: 1,
                new: 1,
                due: 0,
                new_per_day: 20,
                new_today: 1
            },
        ]
    );
}

#[test]
fn get_due_is_read_only_and_both_quiz_tools_carry_the_quiz_rules() {
    assert_eq!(
        Tools::get_due_tool_attr()
            .annotations
            .unwrap()
            .read_only_hint,
        Some(true)
    );
    for tool in [Tools::get_due_tool_attr(), Tools::review_tool_attr()] {
        let d = tool.description.unwrap();
        for rule in [
            "Show only the prompt",
            "never offer choices or hints",
            "typed answer",
            "kana must match exactly",
            "call `review`",
        ] {
            assert!(d.contains(rule), "{} lacks {rule:?}", tool.name);
        }
    }
}

#[tokio::test]
async fn due_cards_carry_their_srs_stage() {
    let h = Harness::new();
    let r = h
        .add_cards(
            "kanji",
            vec![card("日", &["sun"]), card("山", &["mountain"])],
        )
        .await
        .unwrap();
    let learning = h.review(r.created[0], true).await.unwrap();
    h.advance(due(&learning) - h.now());

    let cards = h.get_due(None, None, None).await.unwrap();

    let stages: Vec<_> = cards
        .iter()
        .map(|c| serde_json::to_value(c.stage).unwrap())
        .collect();
    assert_eq!(prompts(&cards), vec!["日", "山"]);
    assert_eq!(stages, ["beginner", "new"]);
}

#[tokio::test]
async fn review_returns_the_srs_stage_which_climbs_on_passes_and_drops_on_a_fail() {
    let h = Harness::new();
    let id = one_card(&h).await;

    let mut stages = vec![];
    for _ in 0..8 {
        let r = h.review(id, true).await.unwrap();
        h.advance(due(&r) - h.now());
        stages.push(r.stage);
    }
    let failed = h.review(id, false).await.unwrap();

    assert!(stages.is_sorted(), "{stages:?}");
    assert_eq!(
        stages[..3],
        [Stage::Beginner, Stage::Adept, Stage::Seasoned]
    );
    assert_eq!(stages.last(), Some(&Stage::Master), "{stages:?}");
    assert_eq!(serde_json::to_value(failed.stage).unwrap(), "beginner");
}
