mod common;

use chrono::Duration;
use common::{Harness, cards, config, due, word};
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{Direction::Meaning, Stage::*, Tools},
};

/// Adds 犬 and returns its meaning Card's id.
async fn dog(h: &Harness) -> i64 {
    let added = h
        .add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();
    added[0].cards[0].id
}

#[tokio::test]
async fn a_pass_schedules_the_card_later_and_returns_its_item_and_answers() {
    let h = Harness::new();
    let id = dog(&h).await;

    let r = h.review(id, true).await.unwrap();

    assert_eq!(due(&r), h.now() + Duration::minutes(10));
    assert_eq!(r.interval, "10 minutes");
    assert_eq!(r.answers, ["dog"]);
    assert_eq!(r.item.fields.written_form(), "犬");
    assert!(!due_ids(&h).await.contains(&id));
    h.advance(Duration::minutes(10));
    assert!(due_ids(&h).await.contains(&id));
}

async fn due_ids(h: &Harness) -> Vec<i64> {
    h.get_due(None, Some(100))
        .await
        .unwrap()
        .iter()
        .map(|c| c.id)
        .collect()
}

#[tokio::test]
async fn a_failed_card_comes_back_as_a_learning_card_within_minutes() {
    let h = Harness::new();
    let id = dog(&h).await;
    for _ in 0..3 {
        let r = h.review(id, true).await.unwrap();
        h.advance_to(&r);
    }

    let r = h.review(id, false).await.unwrap();

    assert_eq!(r.answers, ["dog"]);
    assert_eq!(r.interval, "5 minutes");
    assert!(!due_ids(&h).await.contains(&id));
    h.advance(Duration::minutes(5));
    assert!(due_ids(&h).await.contains(&id));
}

#[tokio::test]
async fn repeated_passes_give_longer_intervals() {
    let h = Harness::new();
    let id = dog(&h).await;

    let mut intervals = vec![];
    for _ in 0..4 {
        let r = h.review(id, true).await.unwrap();
        h.advance_to(&r);
        intervals.push(r.interval);
    }

    // Learning step, then 4 and 15 days with rs-fsrs defaults at 90% retention.
    assert_eq!(intervals[..3], ["10 minutes", "4 days", "15 days"]);
    let last: i64 = intervals[3].trim_end_matches(" days").parse().unwrap();
    assert!(last > 15, "{intervals:?}");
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
    let id = dog(&h).await;
    let r = h.review(id, true).await.unwrap();
    h.advance_to(&r);

    let r = h.review(id, true).await.unwrap();

    assert_eq!(r.interval, "1 day");
}

#[tokio::test]
async fn due_reviews_and_learning_cards_come_oldest_due_first_then_new_cards() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            ["日", "山", "川", "木"]
                .map(|w| word(w, "かな", &["thing"]))
                .into(),
        )
        .await
        .unwrap();
    let meaning = |i: usize| added[i].cards[0].id;
    // 日 passes twice to reach a review interval of days; 山 fails into learning.
    let r = h.review(meaning(0), true).await.unwrap();
    h.advance_to(&r);
    let sun = h.review(meaning(0), true).await.unwrap();
    h.advance(Duration::days(1));
    let r = h.review(meaning(1), false).await.unwrap();
    h.advance_to(&r);
    h.advance(due(&sun) - h.now());

    let due = h.get_due(None, Some(100)).await.unwrap();

    let meanings: Vec<_> = cards(&due)
        .into_iter()
        .filter(|(_, d)| *d == Meaning)
        .map(|(w, _)| w)
        .collect();
    assert_eq!(meanings, ["山", "日", "川", "木"]);
}

#[tokio::test]
async fn reviewing_an_unknown_card_is_an_error() {
    let h = Harness::new();
    dog(&h).await;

    let err = h.review(999, true).await.unwrap_err();

    assert_eq!(err, "unknown card id 999");
}

#[tokio::test]
async fn review_returns_the_srs_stage_which_climbs_on_passes_and_drops_on_a_fail() {
    let h = Harness::new();
    let id = dog(&h).await;

    let mut stages = vec![];
    for _ in 0..8 {
        let r = h.review(id, true).await.unwrap();
        h.advance_to(&r);
        stages.push(r.stage);
    }
    let failed = h.review(id, false).await.unwrap();

    assert!(stages.is_sorted(), "{stages:?}");
    assert_eq!(stages[..3], [Beginner, Adept, Seasoned]);
    assert!(stages.contains(&Expert), "{stages:?}");
    assert_eq!(stages.last(), Some(&Master), "{stages:?}");
    assert_eq!(failed.stage, Beginner);
}

#[tokio::test]
async fn due_cards_carry_their_srs_stage() {
    let h = Harness::new();
    let id = dog(&h).await;
    let r = h.review(id, true).await.unwrap();
    h.advance_to(&r);
    let r = h.review(id, true).await.unwrap();
    h.advance_to(&r);

    let due = h.get_due(None, None).await.unwrap();

    let stages: Vec<_> = due
        .iter()
        .map(|c| serde_json::to_value(c.stage).unwrap())
        .collect();
    assert_eq!(due[0].id, id);
    assert_eq!(stages, ["adept", "new", "new"]);
}

#[test]
fn both_quiz_tools_carry_the_quiz_rules() {
    for tool in [Tools::get_due_tool_attr(), Tools::review_tool_attr()] {
        let d = tool.description.unwrap();
        for rule in [
            "never show the answers before the learner answers",
            "You grade",
            "means the same",
            "must match the kana exactly",
            "romaji fails",
            "means or does the same as an accepted answer",
            "\"I don't know\" is a fail",
            "`update_item`",
            "never pass a wrong answer",
        ] {
            assert!(d.contains(rule), "{} lacks {rule:?}", tool.name);
        }
    }
}
